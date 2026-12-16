//! Type-erased access to every generated type by name ("gocompat.Every",
//! "deleg3.ClientHello"), for the vector tests and the fuzz target.

use greenpack::random::{Random, Rng, Shape};
use greenpack::{Error, Msg, decode_lenient, decode_strict, encode};

/// Lenient decode: trailing byte count and re-encoding.
pub type LenientFn = fn(&[u8]) -> Result<(usize, Vec<u8>), Error>;

/// Operations on one generated type.
pub struct Ops {
    /// Strict decode, then re-encode.
    pub strict: fn(&[u8]) -> Result<Vec<u8>, Error>,
    /// Lenient decode: trailing byte count and re-encoding.
    pub lenient: LenientFn,
    /// The encoding of the zero value.
    pub zero: fn() -> Vec<u8>,
    /// The encoding of a random value.
    pub random: fn(&mut Rng, Shape) -> Vec<u8>,
}

fn zero<T: Msg>() -> Vec<u8> {
    encode(&T::default())
}

fn random<T: Msg + Random>(rng: &mut Rng, shape: Shape) -> Vec<u8> {
    encode(&T::random(rng, shape))
}

fn strict<T: Msg>(b: &[u8]) -> Result<Vec<u8>, Error> {
    decode_strict::<T>(b).map(|v| encode(&v))
}

fn lenient<T: Msg>(b: &[u8]) -> Result<(usize, Vec<u8>), Error> {
    decode_lenient::<T>(b).map(|(v, rest)| (rest.len(), encode(&v)))
}

macro_rules! registry {
    ($($m:ident :: $t:ident),* $(,)?) => {
        /// Every generated type's name, as the vectors spell it.
        pub const ALL: &[&str] = &[$(concat!(stringify!($m), ".", stringify!($t))),*];

        /// The operations for a type, by name.
        pub fn ops(name: &str) -> Option<Ops> {
            $(
                if name == concat!(stringify!($m), ".", stringify!($t)) {
                    return Some(Ops {
                        strict: strict::<crate::$m::$t>,
                        lenient: lenient::<crate::$m::$t>,
                        zero: zero::<crate::$m::$t>,
                        random: random::<crate::$m::$t>,
                    });
                }
            )*
            None
        }
    };
}

// Every generated struct. tests/vectors.rs checks this list against the
// vectors; regenerate it when the schemas gain or lose a struct.
registry! {
    gocompat::Times,
    gocompat::Pair,
    gocompat::Every,
    gocompat::NoZids,
    gocompat::Outer,
    gocompat::Wide,
    deleg3::RootSigned,
    deleg3::NodeSig,
    deleg3::QuorumSigned,
    deleg3::DeviceSigned,
    deleg3::SLHSigned,
    deleg3::ServiceCertTBS,
    deleg3::CapabilityEntry,
    deleg3::TrustBundleTBS,
    deleg3::WitnessEntry,
    deleg3::WitnessSetTBS,
    deleg3::WitnessSig,
    deleg3::WitnessSet,
    deleg3::RootRotationTBS,
    deleg3::RootRotation,
    deleg3::TrustState,
    deleg3::LogEntry,
    deleg3::InclusionProof,
    deleg3::ConsistencyProof,
    deleg3::TreeHeadTBS,
    deleg3::SignedTreeHead,
    deleg3::Logged,
    deleg3::ClientHello,
    deleg3::ServerHelloBody,
    deleg3::ServerHello,
    deleg3::ClientFinishBody,
    deleg3::EnrollFinishBody,
    deleg3::ClientFinish,
    deleg3::ServerFinishBody,
    deleg3::ServerFinish,
    deleg3::ControlMsg,
    deleg3::FetchRequest,
    deleg3::HeartbeatRequest,
    deleg3::CallRef,
    deleg3::StartCall,
    deleg3::EnrollPrompt,
    deleg3::FingerprintSet,
    deleg3::CallAttestationTBS,
    deleg3::CallEndTBS,
    deleg3::TxnRequestTBS,
    deleg3::TxnCommit,
    deleg3::TxnApprovalTBS,
    deleg3::TxnOffer,
    deleg3::DeviceCredential,
    deleg3::EnrollQR,
    deleg3::EnrollApprovalTBS,
    deleg3::BranchEnrollAuthTBS,
    deleg3::BranchEnrollConfirmTBS,
    deleg3::DeviceEnrollment,
    deleg3::DeviceRevokeTBS,
    deleg3::DeviceRevoke,
    deleg3::DeviceList,
    deleg3::SasMismatchTBS,
    deleg3::SasMismatch,
    deleg3::PseudonymCommit,
    deleg3::ReleaseManifestTBS,
    deleg3::ReleaseManifest,
    deleg3::EvidenceMac,
    deleg3::Evidence,
    deleg3::IdpEvidenceTBS,
    deleg3::TelEvidenceTBS,
    deleg3::DaEvidenceTBS,
    deleg3::TxnEvidenceTBS,
}
