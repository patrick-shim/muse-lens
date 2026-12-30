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
    /// 서버를 둘 새 폴더. 설정, 비밀번호, 백업이 모두 그 안에 생깁니다
    #[arg(long)]
    home: PathBuf,
    /// 사진을 둘 폴더. NAS라면 먼저 연결해 두세요
    #[arg(long)]
    photos: PathBuf,
    /// 앱이 찾아올 이 컴퓨터의 집 안 주소. 적지 않으면 스스로 찾습니다
    #[arg(long)]
    address: Option<Ipv4Addr>,
    /// 앱이 찾아올 포트
    #[arg(long, default_value_t = 8081, value_parser = clap::value_parser!(u16).range(1024..))]
    port: u16,
    /// 관리자의 이름
    #[arg(long, default_value = "admin")]
    owner: String,
    /// 관리자의 비밀번호가 든 파일. 14자 이상. -면 표준 입력. 적지 않으면 새로 만들고 어디에 두었는지 알려 줍니다
    #[arg(long)]
    password_file: Option<PathBuf>,
    /// 날짜를 셀 시간대. 적지 않으면 이 컴퓨터의 것
    #[arg(long, value_name = "Asia/Seoul")]
    time_zone: Option<String>,
    /// 바깥에서 여는 주소의 이름. 집 안에서만 쓰면 적지 않습니다
    #[arg(long, requires = "proxy_address")]
    outside_name: Option<String>,
    /// 바깥에서 오는 사람을 데려오는 프록시의 주소
    #[arg(long, requires = "outside_name")]
    proxy_address: Option<Ipv4Addr>,
    /// 이미 쓰는 PostgreSQL 18의 이름. 인증서에 적힌 그대로. 적지 않으면 이 컴퓨터에 새로 만듭니다
    #[arg(long, requires_all = ["database_address", "database_ca", "administrator_password_file"])]
    database_host: Option<String>,
    /// 그 PostgreSQL의 IP 주소
    #[arg(long, requires = "database_host")]
    database_address: Option<IpAddr>,
    /// PostgreSQL의 포트
    #[arg(long, default_value_t = 5432)]
    database_port: u16,
    /// 만들 DB의 이름
    #[arg(long, default_value = DATABASE, requires = "database_host")]
    database_name: String,
    /// 그 PostgreSQL의 인증서를 보증하는 CA 파일
    #[arg(long, requires = "database_host")]
    database_ca: Option<PathBuf>,
    /// 그 PostgreSQL을 관리하는 계정의 이름
    #[arg(long, default_value = "postgres", requires = "database_host")]
    administrator: String,
    /// 그 계정의 비밀번호가 든 파일. -면 표준 입력에서 한 줄. 어디에도 저장하지 않습니다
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
