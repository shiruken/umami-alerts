use crate::api::models::{Metric, MetricValue, Stats};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct ReportData {
    pub website_name: String,
    pub date: String,
    pub report_type: String,
    pub stats: Stats,
    pub bounce_rate: MetricValue,
    pub time_spent: String,
    pub pages: Vec<Metric>,
    pub countries: Vec<Metric>,
    pub browsers: Vec<Metric>,
    pub devices: Vec<Metric>,
    pub referrers: Vec<Metric>,
    pub hosts: Vec<Metric>,
}

#[derive(Debug, Serialize)]
pub struct DigestReportData {
    pub instance_name: String,
    pub date: String,
    pub report_type: String,
    pub total_stats: Stats,
    pub total_bounce_rate: MetricValue,
    pub total_time_spent: String,
    pub total_websites_count: usize,
    pub domain_groups: Vec<DomainGroupData>,
}

#[derive(Debug, Serialize)]
pub struct DomainGroupData {
    pub root_domain: String,
    pub group_stats: Stats,
    pub group_bounce_rate: MetricValue,
    pub group_time_spent: String,
    pub websites: Vec<ReportData>,
}
