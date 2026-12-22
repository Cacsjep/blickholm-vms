//! What a person is told when the database refused or failed.

use bh_db::DbError;
use bh_model::error::ApiError;

/// Why a query failed, which is written to the log on the way.
pub fn query_error(problem: &DbError) -> ApiError {
    bh_log::warn!(
        "A request failed in the database ({}): {problem}",
        problem.code()
    );
    broken_rule(problem).unwrap_or_else(|| problem.api_error())
}

/// What a person did when the database refused it by one of its rules.
fn broken_rule(problem: &DbError) -> Option<ApiError> {
    let rule = match problem {
        DbError::Duplicate { rule } | DbError::BrokenLink { rule } => rule,
        _ => return None,
    };
    let (code, sentence) = match rule.as_str() {
        "bh_device_address_once" => (
            "device.address_taken",
            "Nothing was stored, because this recording server already has a device with this \
             address and port: look for it in the list, or correct the address.",
        ),
        "bh_storage_name_once" => (
            "storage.name_taken",
            "Nothing was stored, because this recording server already has a storage with this \
             name: choose another name.",
        ),
        "bh_device_server_id_fkey" => (
            "server.has_devices",
            "The recording server was not removed, because it still has devices: remove them \
             first.",
        ),
        _ => return None,
    };
    Some(ApiError::new(code, sentence))
}
