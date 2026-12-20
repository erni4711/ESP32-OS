//! Admin document and settings routes over a Services transport.

use crate::admin_documents::{self, Response};
use crate::admin_settings;
use crate::document_client::{self, Transport};
use crate::remote_documents::{self, RemoteDocuments};
use crate::settings_client;

#[derive(Debug)]
pub enum Fault<E> {
    Documents(admin_documents::Fault<remote_documents::Error<E>>),
    Settings(admin_settings::Fault<E>),
}

/// Authenticate and enforce the admin-header policy before calling.
pub fn request<T: Transport>(
    transport: &mut T, method: &str, uri: &str, body: &[u8],
) -> Result<Response, Fault<T::Error>> {
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    if path == "/admin/settings" {
        let mut settings = settings_client::Client::new(transport);
        return admin_settings::handle(&mut settings, method, body).map_err(Fault::Settings);
    }
    let storage = RemoteDocuments::new(document_client::Client::new(transport));
    match admin_documents::request(&storage, method, path, query, body) {
        Some(result) => result.map_err(Fault::Documents),
        None => Ok(admin_documents::error(404, "not found")),
    }
}
