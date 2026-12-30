//! The certificate of a PostgreSQL that is made for this server. Its authority signs this one and
//! nothing else: the key of the authority is never written down.
use muselens_core::{Error, Result};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, SanType, date_time_ymd,
};
use std::net::IpAddr;

pub(super) struct Certificate {
    pub(super) authority: String,
    pub(super) certificate: String,
    pub(super) key: String,
}

fn parameters(name: &str) -> CertificateParams {
    let mut parameters = CertificateParams::default();
    parameters.distinguished_name.push(DnType::CommonName, name);
    // Nobody would be there to replace it in time, and both ends of it are in this computer.
    parameters.not_after = date_time_ymd(2099, 12, 31);
    parameters
}

pub(super) fn of(address: IpAddr) -> Result<Certificate> {
    made(address).map_err(|_| Error::internal("The certificate of the database was not made."))
}
fn made(address: IpAddr) -> std::result::Result<Certificate, rcgen::Error> {
    let mut authority = parameters("MuseLens database authority");
    authority.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    authority.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let authority_key = KeyPair::generate()?;
    let authority_certificate = authority.self_signed(&authority_key)?;

    let mut server = parameters("MuseLens database");
    server.subject_alt_names = vec![SanType::IpAddress(address)];
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let key = KeyPair::generate()?;
    let certificate = server.signed_by(&key, &Issuer::new(authority, authority_key))?;
    Ok(Certificate {
        authority: authority_certificate.pem(),
        certificate: certificate.pem(),
        key: key.serialize_pem(),
    })
}
