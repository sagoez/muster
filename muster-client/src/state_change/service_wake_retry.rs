use std::sync::Arc;

use muster_domain::{coordination::MailArrival, port::WakeRetry};
use muster_protocol::service::ServiceRequest;

use crate::connect::service_access::ServiceAccess;

/// Asks the service `service` reaches to try a mail wake again once the
/// agent idles, when one runs. A service that is absent or of another
/// version is left alone: the mail waits for the agent's hooks.
#[derive(Clone)]
pub struct ServiceWakeRetry {
    /// The service asked.
    service: Arc<dyn ServiceAccess>,
}

impl ServiceWakeRetry {
    /// The retry asking the service `service` reaches.
    pub fn new(service: Arc<dyn ServiceAccess>) -> Self {
        Self { service }
    }
}

impl WakeRetry for ServiceWakeRetry {
    fn retry_when_idle(&self, arrival: &MailArrival) {
        self.service.notify(&ServiceRequest::RetryWake {
            arrival: arrival.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::coordination::AgentId;

    use super::*;
    use crate::connect::fake_service::FakeService;

    /// A retry reaches the service as a `RetryWake` of the same arrival.
    #[test]
    fn a_retry_is_told_to_the_service() {
        let service = Arc::new(FakeService::default());
        let arrival = MailArrival::builder()
            .recipient(AgentId::exactly("reviewer").unwrap())
            .address(None)
            .build();

        ServiceWakeRetry::new(service.clone()).retry_when_idle(&arrival);

        assert_eq!(service.told(), [ServiceRequest::RetryWake { arrival }]);
    }
}
