//! Small helpers shared by the auth and data requests.

use reqwest::{RequestBuilder, Response};
use serde::de::DeserializeOwned;

use crate::error::{Error, Operation};

pub async fn send(request: RequestBuilder, during: Operation) -> Result<Response, Error> {
    request.send().await.map_err(|source| Error::Transport {
        during,
        // The URL adds nothing the operation name does not already say.
        source: source.without_url(),
    })
}

/// Reads the body, giving up once it exceeds `limit` bytes so a misbehaving
/// server cannot make us buffer without bound.
pub async fn read_body(
    mut response: Response,
    during: Operation,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|source| Error::Transport {
        during,
        source: source.without_url(),
    })? {
        if body.len() + chunk.len() > limit {
            return Err(Error::ResponseTooLarge { during });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub fn decode<T: DeserializeOwned>(body: &[u8], during: Operation) -> Result<T, Error> {
    serde_json::from_slice(body).map_err(|source| Error::Decode { during, source })
}
