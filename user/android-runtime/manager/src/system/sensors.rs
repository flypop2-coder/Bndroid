//! The QEMU guest has no physical sensors. Let SensorManager finish
//! discovery with an empty vector instead of retrying ServiceManager
//! forever. This is the native ISensorServer wire interface, whose replies
//! start with a count and have no Java exception header.
use super::*;

const LIST: u32 = 1;
const DYNAMIC: u32 = 4;
const RUNTIME: u32 = 7;
const INJECTION: u32 = 3;
const REPLAY: u32 = 8;
const HAL_REPLAY: u32 = 9;

pub fn query(Query { code, p, out, pkg }: Query<'_>) -> Result {
    match code {
        LIST | DYNAMIC | RUNTIME => {
            let name = p.optional()?.ok_or(BAD_VALUE)?;
            if !name.is_empty() && name != pkg.id.name {
                return Err(PERMISSION_DENIED);
            }
            if code == RUNTIME {
                p.expect(0)?;
            }
            p.finish()?;
            println!("APK_SENSOR_LIST code={code} count=0");
            out.put_int(0)
        }
        INJECTION | REPLAY | HAL_REPLAY => {
            p.finish()?;
            out.put_int(0)
        }
        _ => Err(UNKNOWN),
    }
}
