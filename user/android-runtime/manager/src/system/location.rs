//! Offline AndroidBox has no GNSS receiver, network provider or fused
//! location service. Expose a real manager with an empty provider inventory.
//! No requests are forwarded to the host or another device.
use super::*;

fn criteria(p: &Parcel) -> Result {
    // android.location.Criteria parcel from the checked API 36 framework.
    if bit(p)? {
        for _ in 0..5 {
            bounded(p, 0, 3)?;
        }
        for _ in 0..4 {
            bit(p)?;
        }
    }
    bit(p)?; // enabledOnly
    p.finish()
}

pub fn query(Query { code, p, out, .. }: Query<'_>) -> Result {
    match code {
        LOCATION_LAST | LOCATION_CURRENT | LOCATION_LISTEN | LOCATION_PENDING => {
            // A caller without a session location grant cannot subscribe,
            // retrieve stale fixes, or attach callback objects.
            return out.status(Security);
        }
        LOCATION_ENABLED | LOCATION_PROVIDER_ENABLED => {
            if code == LOCATION_PROVIDER_ENABLED {
                p.name()?;
            }
            if p.int() != Ok(0) || !p.end() {
                return out.status(Security);
            }
        }
        LOCATION_HAS | LOCATION_PROPERTIES => {
            p.name()?;
            p.finish()?;
        }
        LOCATION_PROVIDERS | LOCATION_BEST => criteria(p)?,
        LOCATION_ALL
        | LOCATION_GEOCODER
        | LOCATION_GNSS_MODEL
        | LOCATION_GNSS_YEAR
        | LOCATION_GNSS_BATCH
        | LOCATION_GNSS_TIME
        | LOCATION_GNSS_ANTENNAS => p.finish()?,
        _ => return Err(UNKNOWN),
    }
    match code {
        LOCATION_BEST | LOCATION_GNSS_MODEL => {
            out.success()?;
            out.put_string(None)
        }
        LOCATION_PROPERTIES => out.status(IllegalArgument),
        // Zero represents false, an empty list, absent typed object or
        // hardware capability 0 according to the transaction's return type.
        _ => answer(out, 0),
    }
}
