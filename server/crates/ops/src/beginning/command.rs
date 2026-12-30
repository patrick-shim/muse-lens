//! `muselens-ops prepare`, and how what was written there becomes the wishes of the owner.
use super::{Beginning, Database, Existing, Outside, Wishes, here, settings::DATABASE};
use muselens_core::{Error, Result};
use std::{
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
#[group(id = "wishes")]
pub struct Prepare {
    /// New folder for the server. Its settings, passwords and backups are all made in there
    #[arg(long)]
    home: PathBuf,
    /// Folder for the photos. If it is on a NAS, connect that first
    #[arg(long)]
    photos: PathBuf,
    /// Address of this computer at home, where the apps come to. When left out, it is found
    /// by itself
    #[arg(long)]
    address: Option<Ipv4Addr>,
    /// Port that the apps come to
    #[arg(long, default_value_t = 8081, value_parser = clap::value_parser!(u16).range(1024..))]
    port: u16,
    /// Name of the administrator
    #[arg(long, default_value = "admin")]
    owner: String,
    /// File with the password of the administrator, 14 characters or more. - for the standard
    /// input. When left out, a new one is made and you are told where it is
    #[arg(long)]
    password_file: Option<PathBuf>,
    /// Time zone to count the days in. When left out, that of this computer
    #[arg(long, value_name = "Asia/Seoul")]
    time_zone: Option<String>,
    /// Name of the address that is opened from outside. Leave it out when it is only used at
    /// home
    #[arg(long, requires = "proxy_address")]
    outside_name: Option<String>,
    /// Address of the proxy that brings people from outside
    #[arg(long, requires = "outside_name")]
    proxy_address: Option<Ipv4Addr>,
    /// Name of a PostgreSQL 18 that you already have, as it stands in its certificate. When
    /// left out, a new one is made on this computer
    #[arg(long, requires_all = ["database_address", "database_ca", "administrator_password_file"])]
    database_host: Option<String>,
    /// IP address of that PostgreSQL
    #[arg(long, requires = "database_host")]
    database_address: Option<IpAddr>,
    /// Port of PostgreSQL
    #[arg(long, default_value_t = 5432)]
    database_port: u16,
    /// Name of the database to make
    #[arg(long, default_value = DATABASE, requires = "database_host")]
    database_name: String,
    /// CA file that vouches for the certificate of that PostgreSQL
    #[arg(long, requires = "database_host")]
    database_ca: Option<PathBuf>,
    /// Name of the account that manages that PostgreSQL
    #[arg(long, default_value = "postgres", requires = "database_host")]
    administrator: String,
    /// File with the password of that account. - reads one line from the standard input. It
    /// is kept nowhere
    #[arg(long, requires = "database_host")]
    administrator_password_file: Option<PathBuf>,
}

fn whole(path: &Path) -> Result<PathBuf> {
    std::path::absolute(path).map_err(|_| Error::invalid("A folder has no whole path."))
}

impl Prepare {
    pub fn home(&self) -> Result<PathBuf> {
        whole(&self.home)
    }

    /// `secret` reads a password from a file or the standard input.
    pub fn read(self, secret: impl Fn(&Path) -> Result<String>) -> Result<Beginning> {
        let outside = self.outside_name.zip(self.proxy_address);
        let existing = (
            self.database_host,
            self.database_address,
            self.database_ca,
            self.administrator_password_file,
        );
        let database = match existing {
            (Some(host), Some(address), Some(authority), Some(password)) => {
                Database::Existing(Existing {
                    host,
                    address,
                    port: self.database_port,
                    name: self.database_name,
                    authority,
                    administrator: self.administrator,
                    password: secret(&password)?,
                })
            }
            _ => Database::Own {
                port: self.database_port,
            },
        };
        let password = self.password_file.as_deref().map(&secret).transpose()?;
        Beginning::new(Wishes {
            home: whole(&self.home)?,
            photos: whole(&self.photos)?,
            address: self.address.or_else(here::address).ok_or_else(|| {
                Error::invalid("This computer has no address at home. Name it with --address.")
            })?,
            port: self.port,
            owner: self.owner,
            password,
            time_zone: self.time_zone.or_else(here::time_zone).ok_or_else(|| {
                Error::invalid("This computer has no time zone. Name it with --time-zone.")
            })?,
            outside: outside.map(|(name, proxy)| Outside { name, proxy }),
            database,
        })
    }
}
