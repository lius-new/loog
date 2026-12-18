//! A small reservation ledger with revision checks and auditable transitions.
use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

const DEFAULT_LEASE: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct Id(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Reserved { until: SystemTime },
    Released,
    Fulfilled,
}

#[derive(Clone, Debug)]
pub struct Reservation {
    pub id: Id,
    pub sku: String,
    pub amount: u32,
    pub status: Status,
}

#[derive(Debug)]
pub enum LedgerError {
    UnknownItem(String),
    Insufficient { available: u32, required: u32 },
    Conflict { expected: u64, actual: u64 },
    InvalidState(Id),
    Poisoned,
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownItem(sku) => write!(f, "Unknown item: {sku}"),
            Self::Insufficient { available, required } => {
                write!(f, "Only {available} units available, requested {required}")
            }
            Self::Conflict { expected, actual } => write!(f, "Revision {expected} != {actual}"),
            Self::InvalidState(id) => write!(f, "Invalid reservation state: {id:?}"),
            Self::Poisoned => write!(f, "Ledger lock is unavailable"),
        }
    }
}

impl Error for LedgerError {}

pub type Result<T> = std::result::Result<T, LedgerError>;

#[derive(Default)]
struct State {
    revision: u64,
    balances: BTreeMap<String, u32>,
    reservations: HashMap<Id, Reservation>,
}

#[derive(Clone, Default)]
pub struct Ledger {
    state: Arc<RwLock<State>>,
}

impl Ledger {
    pub fn from_stock<I, S>(stock: I) -> Self
    where
        I: IntoIterator<Item = (S, u32)>,
        S: Into<String>,
    {
        let balances = stock.into_iter().map(|(sku, amount)| (sku.into(), amount)).collect();
        Self { state: Arc::new(RwLock::new(State { balances, ..State::default() })) }
    }

    pub fn reserve(&self, sku: &str, amount: u32, expected: Option<u64>) -> Result<Reservation> {
        let mut state = self.state.write().map_err(|_| LedgerError::Poisoned)?;
        if let Some(expected) = expected {
            if expected != state.revision {
                return Err(LedgerError::Conflict { expected, actual: state.revision });
            }
        }

        let available = state.balances.get_mut(sku)
            .ok_or_else(|| LedgerError::UnknownItem(sku.to_owned()))?;
        if amount > *available {
            return Err(LedgerError::Insufficient { available: *available, required: amount });
        }
        *available -= amount;
        state.revision += 1;
        let id = Id(state.revision);
        let reservation = Reservation {
            id,
            sku: sku.to_owned(),
            amount,
            status: Status::Reserved { until: SystemTime::now() + DEFAULT_LEASE },
        };
        state.reservations.insert(id, reservation.clone());
        Ok(reservation)
    }

    pub fn release(&self, id: Id) -> Result<()> {
        let mut state = self.state.write().map_err(|_| LedgerError::Poisoned)?;
        let reservation = state.reservations.get_mut(&id).ok_or(LedgerError::InvalidState(id))?;
        if !matches!(reservation.status, Status::Reserved { .. }) {
            return Err(LedgerError::InvalidState(id));
        }
        reservation.status = Status::Released;
        let (sku, amount) = (reservation.sku.clone(), reservation.amount);
        *state.balances.entry(sku).or_default() += amount;
        state.revision += 1;
        Ok(())
    }

    pub fn snapshot(&self) -> Result<impl Iterator<Item = (String, u32)>> {
        let state = self.state.read().map_err(|_| LedgerError::Poisoned)?;
        Ok(state.balances.clone().into_iter())
    }
}

macro_rules! stock {
    ($($sku:literal => $amount:expr),+ $(,)?) => {
        Ledger::from_stock([$(($sku, $amount)),+])
    };
}

fn main() -> Result<()> {
    let ledger = stock!("BOX-1001" => 8, "BAG-1002" => 15);
    let reservation = ledger.reserve("BOX-1001", 3, Some(0))?;
    println!("{} units of {} reserved", reservation.amount, reservation.sku);
    ledger.release(reservation.id)?;
    for (sku, available) in ledger.snapshot()? {
        println!("{sku:<12} {available:>4}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_restores_units() -> Result<()> {
        let ledger = stock!("BOX-1001" => 8);
        let reservation = ledger.reserve("BOX-1001", 3, None)?;
        ledger.release(reservation.id)?;
        assert_eq!(ledger.snapshot()?.collect::<Vec<_>>(), vec![("BOX-1001".into(), 8)]);
        Ok(())
    }
}
