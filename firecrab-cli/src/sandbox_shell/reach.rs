//! An ssh target for a sandbox, from the answers of the API. No questions and
//! no output.

use std::net::IpAddr;
use std::path::Path;

use firecrab_api_types::{SshHostKeyResponse, VmResponse};

use super::Failure;
use super::service::Service;
use crate::api_client::ApiError;
use crate::micromanager::ResourceError;
use crate::micromanager::guest_ssh::Target;

/// Longer than any operator key, which `Target::open` checks again.
const KEY_LIMIT: usize = 64 * 1024;

/// What the API knows about the ssh server of a sandbox.
pub(super) struct Identity {
    pub address: IpAddr,
    host_key: String,
    operator_key: String,
}

/// `None` means "not yet": the sandbox has no address, or no keys because it
/// never started.
pub(super) fn target(
    api: &Service,
    home: &Path,
    vm: &VmResponse,
) -> Result<Option<Target>, Failure> {
    let Some(identity) = identity(api, vm)? else {
        return Ok(None);
    };
    Target::open(
        home,
        vm.id,
        identity.address,
        &identity.host_key,
        &identity.operator_key,
    )
    .map(Some)
    .map_err(|error| {
        // The other texts are about the parts inside Firecrab.
        let detail = match error {
            ResourceError::Io(error) => format!(" ({error})"),
            _ => String::new(),
        };
        Failure(format!(
            "Could not prepare the connection to `{}`{detail}. Check the service with `firecrab service status` and try again.",
            vm.name
        ))
    })
}

/// See [`target`] for `None`.
pub(super) fn identity(api: &Service, vm: &VmResponse) -> Result<Option<Identity>, Failure> {
    let Some(address) = &vm.ipv4 else {
        return Ok(None);
    };
    let address = address.parse().map_err(|_| {
        Failure(format!(
            "The Firecrab service gave `{}` an address that is not valid.",
            vm.name
        ))
    })?;
    let path = format!("/api/vms/{}", vm.id);
    let host_key = match api.get::<SshHostKeyResponse>(&format!("{path}/ssh-host-key")) {
        Ok(answer) => answer.public_key,
        Err(ApiError::Http { status: 404, .. }) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let operator_key = match api.get_bytes(&format!("{path}/ssh-key"), KEY_LIMIT) {
        Ok(key) => key,
        // Deleted just now, for example. The next look at the VM says so.
        Err(ApiError::Http { status: 404, .. }) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    Ok(Some(Identity {
        address,
        host_key,
        operator_key: String::from_utf8_lossy(&operator_key).into_owned(),
    }))
}
