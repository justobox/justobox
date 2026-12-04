use serde::{de::DeserializeOwned, Deserialize};
use serde_json::value::RawValue;

const MAX_QUERY_POSITION: i64 = 10_000;
const MAX_QUERY_RESULTS: i64 = 100;
const MAX_LIST_ITEMS: usize = 100;
const MAX_LIST_ITEM_BYTES: usize = 255;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub account_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Get {
    #[serde(rename = "accountId")]
    _account_id: String,
    ids: Option<Box<RawValue>>,
    properties: Option<Box<RawValue>>,
}

impl Get {
    pub fn ids(&self) -> Result<Option<Vec<String>>, &'static str> {
        self.ids.as_deref().map(strings).transpose()
    }

    pub fn properties(&self, allowed: &[&str]) -> Result<Vec<String>, &'static str> {
        let Some(properties) = self.properties.as_deref() else {
            return Ok(allowed.iter().map(|name| name.to_string()).collect());
        };
        let names = strings(properties)?;
        if names.iter().any(|name| !allowed.contains(&name.as_str())) {
            return Err("invalidArguments");
        }
        Ok(names)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    #[serde(rename = "accountId")]
    _account_id: String,
    #[serde(default)]
    pub position: i64,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

impl Query {
    pub fn validate(self) -> Result<Self, &'static str> {
        if !(0..=MAX_QUERY_POSITION).contains(&self.position)
            || !(0..=MAX_QUERY_RESULTS).contains(&self.limit)
        {
            return Err("invalidArguments");
        }
        Ok(self)
    }
}

fn default_limit() -> i64 {
    MAX_QUERY_RESULTS
}

pub fn parse<T: DeserializeOwned>(raw: &RawValue) -> Result<T, &'static str> {
    serde_json::from_str(raw.get()).map_err(|_| "invalidArguments")
}

fn strings(raw: &RawValue) -> Result<Vec<String>, &'static str> {
    let values: Vec<&RawValue> = serde_json::from_str(raw.get()).map_err(|_| "invalidArguments")?;
    if values.len() > MAX_LIST_ITEMS {
        return Err("requestTooLarge");
    }
    values
        .iter()
        .map(|value| {
            let id: String = parse(value)?;
            if id.len() > MAX_LIST_ITEM_BYTES {
                return Err("invalidArguments");
            }
            Ok(id)
        })
        .collect()
}
