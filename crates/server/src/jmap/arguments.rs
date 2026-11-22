use serde_json::Value;

pub type MethodResult = Result<Value, &'static str>;

pub fn keys(args: &Value, allowed: &[&str]) -> Result<(), &'static str> {
    if args
        .as_object()
        .is_some_and(|object| object.keys().all(|key| allowed.contains(&key.as_str())))
    {
        Ok(())
    } else {
        Err("invalidArguments")
    }
}

pub fn number(args: &Value, name: &str, default: i64, max: i64) -> Result<i64, &'static str> {
    let value = match args.get(name) {
        None => default,
        Some(value) => value.as_i64().ok_or("invalidArguments")?,
    };
    if !(0..=max).contains(&value) {
        return Err("invalidArguments");
    }
    Ok(value)
}

pub fn strings(value: &Value) -> Result<Vec<String>, &'static str> {
    let values = value.as_array().ok_or("invalidArguments")?;
    if values.len() > 100 {
        return Err("requestTooLarge");
    }
    values
        .iter()
        .map(|value| {
            value
                .as_str()
                .filter(|id| id.len() <= 255)
                .map(String::from)
                .ok_or("invalidArguments")
        })
        .collect()
}

pub fn properties(args: &Value, allowed: &[&str]) -> Result<Vec<String>, &'static str> {
    match args.get("properties") {
        None | Some(Value::Null) => Ok(allowed.iter().map(|s| s.to_string()).collect()),
        Some(value) => {
            let names = strings(value)?;
            if names.iter().any(|name| !allowed.contains(&name.as_str())) {
                return Err("invalidArguments");
            }
            Ok(names)
        }
    }
}

pub fn select(mut object: Value, properties: &[String]) -> Value {
    object
        .as_object_mut()
        .unwrap()
        .retain(|key, _| key == "id" || properties.contains(key));
    object
}
