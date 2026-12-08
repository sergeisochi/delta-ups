//! SNMPv1 + UPS-MIB (RFC 1628) для сетевых карт Delta InsightPower.
//!
//! Карта понимает **только SNMPv1**: community `public`, read-only. Часть значений лежит в
//! табличных ветках (`33.1.3.3.1.*`, `33.1.4.4.1.*` с индексом 1), а не в скалярах `.0`,
//! поэтому читаем их конкретными OID, а не через обход дерева.

pub mod ber;
pub mod oid;
pub mod ups;

pub use ber::{encode_get, parse_response, Value};
pub use oid::{OidDef, OIDS};
pub use ups::{read_ups, OutputSource, UpsConfig, UpsData, UpsError};

/// UDP-порт SNMP.
pub const SNMP_PORT: u16 = 161;
/// Community по умолчанию у Delta InsightPower.
pub const DEFAULT_COMMUNITY: &str = "public";
