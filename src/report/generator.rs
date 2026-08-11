use chrono::{DateTime, Datelike, TimeZone, Utc};
use futures::stream::{self, StreamExt};
use handlebars::Handlebars;
use lettre::{
    message::{header, Message, MultiPart},
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
};
use std::sync::Arc;
use tracing::{debug, error, info};

use super::{
    helpers,
    models::{DigestReportData, DomainGroupData, ReportData},
};
use crate::{
    api::client::UmamiClient,
    api::models::{MetricValue, Stats, StatsComparison, UmamiWebsite},
    config::models::{InstanceConfig, ReportType, SmtpConfig, WebsiteConfig},
    error::{AppError, Result},
};

#[derive(Debug)]
struct TimeRange {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    label: String,
}

#[derive(Clone)]
pub struct ReportGenerator {
    template: Arc<Handlebars<'static>>,
}

impl ReportGenerator {
    pub fn new(template: Arc<Handlebars<'static>>) -> Self {
        Self { template }
    }

    pub async fn generate_and_send(
        &self,
        client: &UmamiClient,
        dry_run: &bool,
        website: &WebsiteConfig,
        report_type: &ReportType,
        smtp_config: &SmtpConfig,
        token: &str,
    ) -> Result<()> {
        info!("Generating report for website: {}", website.name);

        let time_range = self.calculate_time_range(&website.timezone, report_type)?;
        let report_data = self
            .fetch_report_data(client, website, token, time_range, report_type)
            .await?;
        let html = self.render_report(&report_data)?;

        if *dry_run {
            info!("Dry run enabled, will not send an email");
        } else {
            self.send_email(
                smtp_config,
                &website.recipients,
                &format!(
                    "{} Analytics Report - {} - {}",
                    report_type, website.name, report_data.date
                ),
                &html,
            )
            .await?;
        }

        info!("Successfully sent report for website: {}", website.name);
        Ok(())
    }

    pub async fn generate_and_send_instance_digest(
        &self,
        client: &UmamiClient,
        dry_run: &bool,
        max_concurrent_jobs: usize,
        instance_name: &str,
        instance: &InstanceConfig,
        report_type: &ReportType,
        smtp_config: &SmtpConfig,
        token: &str,
    ) -> Result<()> {
        info!("Fetching website list for instance: {}", instance_name);
        let websites = client.get_websites(token).await?;

        let filtered: Vec<UmamiWebsite> = websites
            .into_iter()
            .filter(|w| {
                if !instance.include_websites.is_empty() {
                    let matches = instance.include_websites.iter().any(|inc| {
                        w.name.contains(inc)
                            || w.id == *inc
                            || w.domain.as_ref().map_or(false, |d| d.contains(inc))
                    });
                    if !matches {
                        return false;
                    }
                }
                if !instance.exclude_websites.is_empty() {
                    let matches = instance.exclude_websites.iter().any(|exc| {
                        w.name.contains(exc)
                            || w.id == *exc
                            || w.domain.as_ref().map_or(false, |d| d.contains(exc))
                    });
                    if matches {
                        return false;
                    }
                }
                true
            })
            .collect();

        if filtered.is_empty() {
            info!("No websites matched for instance digest: {}", instance_name);
            return Ok(());
        }

        let time_range = self.calculate_time_range(&instance.timezone, report_type)?;
        info!(
            "Generating digest for {} websites on instance: {}",
            filtered.len(),
            instance_name
        );

        let concurrency = max_concurrent_jobs.max(1);
        let site_reports: Vec<(&UmamiWebsite, ReportData)> = stream::iter(&filtered)
            .map(|site| {
                let time_range = &time_range;
                async move {
                    let res = self
                        .fetch_report_data_for_site(
                            client,
                            &site.id,
                            &site.name,
                            site.domain.as_deref(),
                            token,
                            time_range,
                            report_type,
                        )
                        .await;
                    (site, res)
                }
            })
            .buffer_unordered(concurrency)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .filter_map(|(site, res)| match res {
                Ok(data) => Some((site, data)),
                Err(e) => {
                    error!("Failed to fetch report for site {}: {}", site.name, e);
                    None
                }
            })
            .collect();

        if site_reports.is_empty() {
            return Err(AppError::task(format!(
                "Failed to fetch data for all websites in instance {}",
                instance_name
            )));
        }

        let mut total_pageviews = 0.0;
        let mut total_visitors = 0.0;
        let mut total_visits = 0.0;
        let mut total_bounces = 0.0;
        let mut total_time = 0.0;

        let mut comp_pageviews = 0.0;
        let mut comp_visitors = 0.0;
        let mut comp_visits = 0.0;
        let mut comp_bounces = 0.0;
        let mut comp_totaltime = 0.0;

        let mut domain_map: std::collections::BTreeMap<String, Vec<ReportData>> =
            std::collections::BTreeMap::new();

        for (site, report) in site_reports {
            total_pageviews += report.stats.pageviews;
            total_visitors += report.stats.visitors;
            total_visits += report.stats.visits;
            total_bounces += report.stats.bounces;
            total_time += report.stats.totaltime;

            comp_pageviews += report.stats.comparison.pageviews;
            comp_visitors += report.stats.comparison.visitors;
            comp_visits += report.stats.comparison.visits;
            comp_bounces += report.stats.comparison.bounces;
            comp_totaltime += report.stats.comparison.totaltime;

            let root_domain = if instance.group_by_domain {
                let domain_str = site
                    .domain
                    .as_deref()
                    .unwrap_or(&report.website_name);
                helpers::extract_root_domain(domain_str)
            } else {
                "All Websites".to_string()
            };

            domain_map.entry(root_domain).or_default().push(report);
        }

        let total_stats = Stats {
            pageviews: total_pageviews,
            visitors: total_visitors,
            visits: total_visits,
            bounces: total_bounces,
            totaltime: total_time,
            comparison: StatsComparison {
                pageviews: comp_pageviews,
                visitors: comp_visitors,
                visits: comp_visits,
                bounces: comp_bounces,
                totaltime: comp_totaltime,
            },
        };

        let total_bounce_rate = MetricValue {
            value: if total_visits > 0.0 {
                (total_bounces / total_visits * 100.0).min(100.0)
            } else {
                0.0
            },
            prev: if comp_visits > 0.0 {
                (comp_bounces / comp_visits * 100.0).min(100.0)
            } else {
                0.0
            },
        };

        let total_time_spent = helpers::format_time_spent(total_time, total_visits);

        let mut domain_groups = Vec::new();
        for (root_domain, mut websites) in domain_map {
            websites.sort_by(|a, b| a.website_name.to_lowercase().cmp(&b.website_name.to_lowercase()));
            let mut g_pageviews = 0.0;
            let mut g_visitors = 0.0;
            let mut g_visits = 0.0;
            let mut g_bounces = 0.0;
            let mut g_time = 0.0;
            let mut cg_pageviews = 0.0;
            let mut cg_visitors = 0.0;
            let mut cg_visits = 0.0;
            let mut cg_bounces = 0.0;
            let mut cg_time = 0.0;

            for w in &websites {
                g_pageviews += w.stats.pageviews;
                g_visitors += w.stats.visitors;
                g_visits += w.stats.visits;
                g_bounces += w.stats.bounces;
                g_time += w.stats.totaltime;
                cg_pageviews += w.stats.comparison.pageviews;
                cg_visitors += w.stats.comparison.visitors;
                cg_visits += w.stats.comparison.visits;
                cg_bounces += w.stats.comparison.bounces;
                cg_time += w.stats.comparison.totaltime;
            }

            let group_stats = Stats {
                pageviews: g_pageviews,
                visitors: g_visitors,
                visits: g_visits,
                bounces: g_bounces,
                totaltime: g_time,
                comparison: StatsComparison {
                    pageviews: cg_pageviews,
                    visitors: cg_visitors,
                    visits: cg_visits,
                    bounces: cg_bounces,
                    totaltime: cg_time,
                },
            };

            let group_bounce_rate = MetricValue {
                value: if g_visits > 0.0 {
                    (g_bounces / g_visits * 100.0).min(100.0)
                } else {
                    0.0
                },
                prev: if cg_visits > 0.0 {
                    (cg_bounces / cg_visits * 100.0).min(100.0)
                } else {
                    0.0
                },
            };

            let group_time_spent = helpers::format_time_spent(g_time, g_visits);

            domain_groups.push(DomainGroupData {
                root_domain,
                group_stats,
                group_bounce_rate,
                group_time_spent,
                websites,
            });
        }

        let total_websites_count = filtered.len();
        let digest_data = DigestReportData {
            instance_name: instance_name.to_string(),
            date: time_range.label,
            report_type: report_type.to_string(),
            total_stats,
            total_bounce_rate,
            total_time_spent,
            total_websites_count,
            domain_groups,
        };

        let html = self.render_digest_report(&digest_data)?;

        if *dry_run {
            info!("Dry run enabled, will not send digest email");
        } else {
            self.send_email(
                smtp_config,
                &instance.recipients,
                &format!(
                    "Umami {} Analytics Digest - {}",
                    report_type, digest_data.date
                ),
                &html,
            )
            .await?;
        }

        info!("Successfully sent digest report for instance: {}", instance_name);
        Ok(())
    }

    fn calculate_time_range(&self, timezone: &str, report_type: &ReportType) -> Result<TimeRange> {
        let tz: chrono_tz::Tz = timezone.parse().map_err(|e| {
            error!("Invalid timezone {}: {}", timezone, e);
            AppError::Config(format!("Invalid timezone: {e}"))
        })?;

        let now = Utc::now().with_timezone(&tz);
        let yesterday = now - chrono::Duration::days(1);

        let (start, end, label) = match report_type {
            ReportType::Daily => {
                debug!(
                    "Calculating daily report for {}",
                    yesterday.format("%Y-%m-%d")
                );
                let start_local = tz
                    .with_ymd_and_hms(
                        yesterday.year(),
                        yesterday.month(),
                        yesterday.day(),
                        0,
                        0,
                        0,
                    )
                    .unwrap();
                let end_local =
                    start_local + chrono::Duration::days(1) - chrono::Duration::seconds(1);
                let label = yesterday.format("%B %d, %Y").to_string();
                (
                    start_local.with_timezone(&Utc),
                    end_local.with_timezone(&Utc),
                    label,
                )
            }
            ReportType::Weekly => {
                debug!(
                    "Calculating weekly report ending: {}",
                    yesterday.format("%Y-%m-%d")
                );
                let end_local = tz
                    .with_ymd_and_hms(
                        yesterday.year(),
                        yesterday.month(),
                        yesterday.day(),
                        23,
                        59,
                        59,
                    )
                    .unwrap();
                let start_local =
                    end_local - chrono::Duration::days(7) + chrono::Duration::seconds(1);
                let label = format!(
                    "{} \u{2013} {}",
                    start_local.format("%B %d"),
                    end_local.format("%B %d, %Y")
                );
                (
                    start_local.with_timezone(&Utc),
                    end_local.with_timezone(&Utc),
                    label,
                )
            }
            ReportType::Monthly => {
                // Previous calendar month: first day 00:00:00 through last day 23:59:59
                let first_of_this_month = tz
                    .with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
                    .unwrap();
                let last_of_prev_month = first_of_this_month - chrono::Duration::seconds(1);
                let first_of_prev_month = tz
                    .with_ymd_and_hms(
                        last_of_prev_month.year(),
                        last_of_prev_month.month(),
                        1,
                        0,
                        0,
                        0,
                    )
                    .unwrap();
                let label = last_of_prev_month.format("%B %Y").to_string();
                debug!("Calculating monthly report for {}", label);
                (
                    first_of_prev_month.with_timezone(&Utc),
                    last_of_prev_month.with_timezone(&Utc),
                    label,
                )
            }
        };

        debug!("Time range: {} to {}", start, end);
        Ok(TimeRange { start, end, label })
    }

    async fn fetch_report_data_for_site(
        &self,
        client: &UmamiClient,
        site_id: &str,
        site_name: &str,
        site_domain: Option<&str>,
        token: &str,
        time_range: &TimeRange,
        report_type: &ReportType,
    ) -> Result<ReportData> {
        debug!(
            "Fetching metrics for site {} in time range: {} to {}",
            site_name, time_range.start, time_range.end
        );

        let start_at = time_range.start.timestamp_millis();
        let end_at = time_range.end.timestamp_millis();

        let (stats, mut pages, countries, browsers, devices, referrers) = tokio::try_join!(
            client.get_stats(token, site_id, start_at, end_at),
            client.get_metrics(token, site_id, "path", start_at, end_at, 10),
            client.get_metrics(token, site_id, "country", start_at, end_at, 10),
            client.get_metrics(token, site_id, "browser", start_at, end_at, 5),
            client.get_metrics(token, site_id, "device", start_at, end_at, 5),
            client.get_metrics(token, site_id, "referrer", start_at, end_at, 5),
        )?;

        let hosts = client
            .get_metrics(token, site_id, "hostname", start_at, end_at, 10)
            .await
            .unwrap_or_default();

        let host_for_path = site_domain.unwrap_or(site_name);
        helpers::format_pages_list(&mut pages, &hosts, host_for_path);

        let bounce_rate = MetricValue {
            value: if stats.visits > 0.0 {
                (stats.bounces / stats.visits * 100.0).min(100.0)
            } else {
                0.0
            },
            prev: if stats.comparison.visits > 0.0 {
                (stats.comparison.bounces / stats.comparison.visits * 100.0).min(100.0)
            } else {
                0.0
            },
        };

        let time_spent = helpers::format_time_spent(stats.totaltime, stats.visits);

        Ok(ReportData {
            website_name: site_name.to_string(),
            date: time_range.label.clone(),
            report_type: report_type.to_string(),
            stats,
            bounce_rate,
            time_spent,
            pages,
            countries,
            browsers,
            devices,
            referrers,
            hosts,
        })
    }

    async fn fetch_report_data(
        &self,
        client: &UmamiClient,
        website: &WebsiteConfig,
        token: &str,
        time_range: TimeRange,
        report_type: &ReportType,
    ) -> Result<ReportData> {
        self.fetch_report_data_for_site(
            client,
            &website.id,
            &website.name,
            None,
            token,
            &time_range,
            report_type,
        )
        .await
    }

    fn render_report(&self, data: &ReportData) -> Result<String> {
        debug!("Rendering report template");

        self.template.render("email", &data).map_err(|e| {
            error!("Failed to render template: {}", e);
            AppError::Template(format!("Failed to render report: {e}"))
        })
    }

    fn render_digest_report(&self, data: &DigestReportData) -> Result<String> {
        debug!("Rendering digest report template");

        self.template.render("digest_email", &data).map_err(|e| {
            error!("Failed to render digest template: {}", e);
            AppError::Template(format!("Failed to render digest report: {e}"))
        })
    }

    async fn send_email(
        &self,
        config: &SmtpConfig,
        recipients: &[String],
        subject: &str,
        html_content: &str,
    ) -> Result<()> {
        debug!("Sending email to {} recipients", recipients.len());

        let creds = Credentials::new(config.username.clone(), config.password.clone());

        let tls_parameters = if config.tls {
            let tls_params = if config.skip_tls_verify {
                TlsParameters::builder(config.host.clone())
                    .dangerous_accept_invalid_certs(true)
                    .build()?
            } else {
                TlsParameters::new(config.host.clone())?
            };
            Tls::Required(tls_params)
        } else {
            Tls::None
        };

        let mailer = AsyncSmtpTransport::<Tokio1Executor>::relay(&config.host)?
            .credentials(creds)
            .port(config.port)
            .tls(tls_parameters)
            .timeout(Some(std::time::Duration::from_secs(config.timeout_seconds)))
            .build();

        let from_address: lettre::message::Mailbox = config.from.parse()?;

        for recipient in recipients {
            let email = Message::builder()
                .from(from_address.clone())
                .to(recipient.parse()?)
                .subject(subject)
                .multipart(
                    MultiPart::alternative().singlepart(
                        lettre::message::SinglePart::builder()
                            .header(header::ContentType::TEXT_HTML)
                            .body(html_content.to_string()),
                    ),
                )?;

            match mailer.send(email).await {
                Ok(_) => debug!("Email sent successfully to {}", recipient),
                Err(e) => {
                    error!("Failed to send email to {}: {}", recipient, e);
                    return Err(AppError::Smtp(format!(
                        "Failed to send email to {recipient}: {e}"
                    )));
                }
            }
        }

        Ok(())
    }
}
