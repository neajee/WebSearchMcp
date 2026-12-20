use crate::models::LogRecord;
use chrono::Utc;
use serde_json::Value;
use tokio::sync::mpsc;

#[derive(Clone)]
pub struct ServiceLogger {
    tx: mpsc::UnboundedSender<LogRecord>,
}

impl ServiceLogger {
    pub fn new(tx: mpsc::UnboundedSender<LogRecord>) -> Self {
        Self { tx }
    }

    pub fn log(&self, level: &str, logger: &str, message: &str, event: Option<&str>, data: Value) {
        let mut fields = serde_json::Map::new();
        if let Some(event_name) = event {
            fields.insert("event".to_string(), Value::String(event_name.to_string()));
        }
        if let Value::Object(map) = data {
            for (key, value) in map {
                if key != "event" {
                    fields.insert(key, value);
                }
            }
        }
        let record = LogRecord {
            timestamp: Utc::now().to_rfc3339(),
            level: level.to_uppercase(),
            logger: logger.to_string(),
            message: message.to_string(),
            event: event.map(str::to_string),
            fields,
        };
        let mut object = serde_json::Map::new();
        object.insert(
            "timestamp".to_string(),
            Value::String(record.timestamp.clone()),
        );
        object.insert("level".to_string(), Value::String(record.level.clone()));
        object.insert("logger".to_string(), Value::String(record.logger.clone()));
        object.insert("message".to_string(), Value::String(record.message.clone()));
        for (key, value) in &record.fields {
            object.insert(key.clone(), value.clone());
        }
        println!("{}", Value::Object(object));
        let _ = self.tx.send(record);
    }

    pub fn info(&self, logger: &str, message: &str) {
        self.log("INFO", logger, message, None, Value::Null);
    }

    pub fn warn(&self, logger: &str, message: &str) {
        self.log("WARNING", logger, message, None, Value::Null);
    }

    pub fn error(&self, logger: &str, message: &str) {
        self.log("ERROR", logger, message, None, Value::Null);
    }
}
