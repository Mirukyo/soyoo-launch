pub mod aliyun_bailian;
pub mod audio;
pub mod google_provider;
pub mod openai_compat;

use std::sync::OnceLock;
use std::time::Duration;

pub fn shared_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}
