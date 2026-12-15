//! The cost of the energy bought and sold: `GET /energy/cost`, and a grid day's cost.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What one house-local day cost, in `currency`. Subscription is the day's share of the month.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DayCost {
    pub currency: String,
    /// The label of the period in force that day.
    pub supplier: Option<String>,
    /// Bought off-peak.
    pub off_peak: f64,
    /// Bought at peak.
    pub peak: f64,
    pub subscription: f64,
    /// Income from the energy exported (listed separately; subtracted only in `total`).
    pub export: f64,
    /// `off_peak + peak + subscription - export`.
    pub total: f64,
}

/// How the cost rows are bucketed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CostPer {
    Day,
    #[default]
    Month,
}

impl CostPer {
    pub fn parse(s: &str) -> Option<CostPer> {
        match s {
            "day" => Some(CostPer::Day),
            "month" => Some(CostPer::Month),
            _ => None,
        }
    }
}

/// kWh over a row or the whole range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CostKwh {
    pub off_peak: f64,
    pub peak: f64,
    pub export: f64,
    /// Solar produced, when a production counter exists.
    pub solar: Option<f64>,
    /// Solar consumed in the house (produced minus exported, never below 0 in an hour).
    pub solar_used: Option<f64>,
}

/// The money of a row or the whole range, in the response's currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CostAmounts {
    pub off_peak: f64,
    pub peak: f64,
    pub subscription: f64,
    pub export: f64,
    pub total: f64,
}

/// One day or month of the report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CostRow {
    /// `YYYY-MM-DD`; for a month, its first day.
    pub start: String,
    pub kwh: CostKwh,
    /// Unset when no price period covers the row.
    pub cost: Option<CostAmounts>,
    /// What the solar energy used in the house saved at the prices in force.
    pub solar_saving: Option<f64>,
    pub supplier: Option<String>,
    /// Elapsed hours with a reading in any requested counter (bought, sold or solar), out of
    /// `hours_expected`.
    pub hours_covered: u32,
    pub hours_expected: u32,
}

/// The sums over the requested range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CostTotals {
    pub kwh: CostKwh,
    pub cost: Option<CostAmounts>,
    pub solar_saving: Option<f64>,
    /// Days of the range no period covers (every day when no currency is set).
    pub days_without_price: u32,
    pub hours_covered: u32,
    pub hours_expected: u32,
}

/// `GET /energy/cost?from=&to=&per=`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EnergyCost {
    /// `YYYY-MM-DD`, inclusive.
    pub from: String,
    pub to: String,
    pub per: CostPer,
    pub currency: Option<String>,
    pub rows: Vec<CostRow>,
    pub totals: CostTotals,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cost_per_parses() {
        assert_eq!(CostPer::parse("day"), Some(CostPer::Day));
        assert_eq!(CostPer::parse("month"), Some(CostPer::Month));
        assert_eq!(CostPer::parse("week"), None);
        assert_eq!(CostPer::default(), CostPer::Month);
        assert_eq!(serde_json::to_value(CostPer::Day).unwrap(), json!("day"));
    }
}
