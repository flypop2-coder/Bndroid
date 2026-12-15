//! Encode a guest network snapshot and Android default-listener callback.
//! A session can contain a fixed set of individual routes. It never
//! advertises a public default route, unrestricted Internet or validation.
use super::*;
use std::net::Ipv4Addr;
const NC: &str = "android/net/NetworkCapabilities";
const CM: &str = "android/net/ConnectivityManager";
const LOCAL: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 15);
const ID: i32 = 100;
struct Snapshot {
    network: Obj,
    info: Obj,
    caps: Obj,
    link: Obj,
}

fn targets(s: &str) -> Result<Vec<Ipv4Addr>> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let addr = part.parse::<Ipv4Addr>()?;
        ensure!(
            addr != LOCAL
                && !addr.is_loopback()
                && (1..224).contains(&addr.octets()[0])
                && !out.contains(&addr)
                && out.len() < 16
                && part == addr.to_string(),
            "invalid virtual host"
        );
        out.push(addr);
    }
    Ok(out)
}
fn ip(vm: &Vm, addr: Ipv4Addr) -> Result<Obj> {
    vm.factory(
        "java/net/InetAddress",
        "getByAddress",
        "([B)Ljava/net/InetAddress;",
        &[o(&vm.byte_array(&addr.octets())?)],
    )
}

impl Snapshot {
    fn new(vm: &Vm, addresses: &str) -> Result<Self> {
        let network = vm.construct("android/net/Network", "(I)V", &[n(ID)])?;
        let info = vm.construct(
            "android/net/NetworkInfo",
            "(IILjava/lang/String;Ljava/lang/String;)V",
            &[
                n(vm.constant(CM, "TYPE_TEST")?),
                n(0),
                o(&vm.string("TEST")?),
                o(&vm.string("")?),
            ],
        )?;
        vm.void(&info, "setIsAvailable", "(Z)V", &[z(true)])?;
        let connected = vm.static_field(
            "android/net/NetworkInfo$DetailedState",
            "CONNECTED",
            "Landroid/net/NetworkInfo$DetailedState;",
        )?;
        vm.void(
            &info,
            "setDetailedState",
            "(Landroid/net/NetworkInfo$DetailedState;Ljava/lang/String;Ljava/lang/String;)V",
            &[o(&connected), nil(), nil()],
        )?;
        let caps = vm.empty(NC)?;
        vm.object(
            &caps,
            "addTransportType",
            "(I)Landroid/net/NetworkCapabilities;",
            &[n(vm.constant(NC, "TRANSPORT_TEST")?)],
        )?;
        for key in [
            "NET_CAPABILITY_FOREGROUND",
            "NET_CAPABILITY_NOT_SUSPENDED",
            "NET_CAPABILITY_NOT_ROAMING",
        ] {
            vm.object(
                &caps,
                "addCapability",
                "(I)Landroid/net/NetworkCapabilities;",
                &[n(vm.constant(NC, key)?)],
            )?;
        }
        let link = vm.empty("android/net/LinkProperties")?;
        let iface = vm.string("bntcp0")?;
        vm.void(
            &link,
            "setInterfaceName",
            "(Ljava/lang/String;)V",
            &[o(&iface)],
        )?;
        let source = vm.construct(
            "android/net/LinkAddress",
            "(Ljava/net/InetAddress;I)V",
            &[o(&ip(vm, LOCAL)?), n(32)],
        )?;
        vm.void(
            &link,
            "setLinkAddresses",
            "(Ljava/util/Collection;)V",
            &[o(&vm.list(&[source])?)],
        )?;
        for addr in targets(addresses)? {
            let prefix = vm.construct(
                "android/net/IpPrefix",
                "(Ljava/net/InetAddress;I)V",
                &[o(&ip(vm, addr)?), n(32)],
            )?;
            let route = vm.construct(
                "android/net/RouteInfo",
                "(Landroid/net/IpPrefix;Ljava/net/InetAddress;Ljava/lang/String;)V",
                &[o(&prefix), nil(), o(&iface)],
            )?;
            ensure!(
                vm.boolean(
                    &link,
                    "addRoute",
                    "(Landroid/net/RouteInfo;)Z",
                    &[o(&route)]
                )?,
                "route not accepted"
            );
        }
        Ok(Self {
            network,
            info,
            caps,
            link,
        })
    }
    fn available(&self, target: &Wire, request: &Obj) -> Result<()> {
        let vm = target.vm;
        let message = vm.factory(
            "android/os/Message",
            "obtain",
            "()Landroid/os/Message;",
            &[],
        )?;
        vm.set_num(&message, "what", vm.constant(CM, "CALLBACK_AVAILABLE")?)?;
        let data = vm.empty("android/os/Bundle")?;
        for (key, value) in [
            ("NetworkRequest", request),
            ("Network", &self.network),
            ("NetworkCapabilities", &self.caps),
            ("LinkProperties", &self.link),
        ] {
            vm.void(
                &data,
                "putParcelable",
                "(Ljava/lang/String;Landroid/os/Parcelable;)V",
                &[o(&vm.string(key)?), o(value)],
            )?;
        }
        vm.void(&message, "setData", "(Landroid/os/Bundle;)V", &[o(&data)])?;
        target.typed(&message)?;
        vm.void(&message, "recycle", "()V", &[])
    }
}

fn template(target: &Wire, snapshot: Option<&Snapshot>, one: &Obj, two: &Obj) -> Result<()> {
    let vm = target.vm;
    let a = Wire::new(vm)?;
    let b = Wire::new(vm)?;
    for (parcel, request) in [(&a, one), (&b, two)] {
        if let Some(net) = snapshot {
            net.available(parcel, request)?
        } else {
            parcel.typed(request)?
        }
        ensure!(!parcel.has_fds()?, "unexpected network descriptor");
    }
    let size = a.size()?;
    ensure!(size == b.size()? && size % 4 == 0, "network template size");
    a.seek(0)?;
    b.seek(0)?;
    let mut offset = None;
    for pos in (0..size).step_by(4) {
        let x = vm.int(&a.obj, "readInt", "()I", &[])?;
        let y = vm.int(&b.obj, "readInt", "()I", &[])?;
        if x != y {
            ensure!(
                pos >= 4 && x == 1 && y == 2 && offset.replace(pos).is_none(),
                "ambiguous network request id"
            );
        }
    }
    target.int(offset.context("missing network request id")?)?;
    target.int(size)?;
    target.append(&a, 0, size)
}

fn request_pair(vm: &Vm, kind: &str, caps: &Obj) -> Result<(i32, Obj, Obj)> {
    let track = vm.static_field(
        "android/net/NetworkRequest$Type",
        kind,
        "Landroid/net/NetworkRequest$Type;",
    )?;
    let create = |id| {
        vm.construct(
            "android/net/NetworkRequest",
            "(Landroid/net/NetworkCapabilities;IILandroid/net/NetworkRequest$Type;)V",
            &[o(caps), n(-1), n(id), o(&track)],
        )
    };
    Ok((
        vm.int(&track, "ordinal", "()I", &[])?,
        create(1)?,
        create(2)?,
    ))
}

fn capabilities(
    vm: &Vm,
    uid: i32,
    internet: bool,
    transport: Option<&str>,
    validated: bool,
    include_vpn: bool,
) -> Result<Obj> {
    let builder = vm.empty("android/net/NetworkRequest$Builder")?;
    for (enabled, capability) in [
        (internet, "NET_CAPABILITY_INTERNET"),
        (validated, "NET_CAPABILITY_VALIDATED"),
    ] {
        if enabled {
            vm.object(
                &builder,
                "addCapability",
                "(I)Landroid/net/NetworkRequest$Builder;",
                &[n(vm.constant(NC, capability)?)],
            )?;
        }
    }
    // Chromium listens for Internet networks regardless of the VPN
    // transport. This only broadens its passive callback filter.
    if include_vpn {
        vm.object(
            &builder,
            "removeCapability",
            "(I)Landroid/net/NetworkRequest$Builder;",
            &[n(vm.constant(NC, "NET_CAPABILITY_NOT_VPN")?)],
        )?;
    }
    if let Some(name) = transport {
        vm.object(
            &builder,
            "addTransportType",
            "(I)Landroid/net/NetworkRequest$Builder;",
            &[n(vm.constant(NC, name)?)],
        )?;
    }
    let request = vm.object(&builder, "build", "()Landroid/net/NetworkRequest;", &[])?;
    let caps = vm.field(
        &request,
        "networkCapabilities",
        "Landroid/net/NetworkCapabilities;",
    )?;
    // The stage process is trusted, but it is not the UID of the caller.
    vm.object(
        &caps,
        "setSingleUid",
        "(I)Landroid/net/NetworkCapabilities;",
        &[n(uid)],
    )?;
    Ok(caps)
}

pub fn write(target: &Wire, addresses: Option<&str>, uid: i32, change: bool) -> Result<i32> {
    let vm = target.vm;
    let (kind, one, two) = request_pair(vm, "TRACK_DEFAULT", &vm.empty(NC)?)?;
    target.int(kind)?;
    template(target, None, &one, &two)?;
    if change {
        let caps = capabilities(vm, uid, true, None, false, false)?;
        let (kind, a, b) = request_pair(vm, "REQUEST", &caps)?;
        target.int(kind)?;
        target.item(&caps)?;
        template(target, None, &a, &b)?;
    }
    // Passive listeners may observe an offline network without holding
    // CHANGE_NETWORK_STATE. Match complete framework parcels for this UID.
    let filters = [
        (false, None, false, false),
        (true, None, false, false),
        (true, None, true, false),
        (false, Some("TRANSPORT_WIFI"), false, false),
        (false, Some("TRANSPORT_CELLULAR"), false, false),
        (true, Some("TRANSPORT_WIFI"), false, false),
        (true, Some("TRANSPORT_CELLULAR"), false, false),
        (true, None, false, true),
    ];
    target.count(filters.len())?;
    for (internet, transport, validated, include_vpn) in filters {
        let caps = capabilities(vm, uid, internet, transport, validated, include_vpn)?;
        let (_, a, b) = request_pair(vm, "LISTEN", &caps)?;
        target.item(&caps)?;
        template(target, None, &a, &b)?;
    }
    let Some(addresses) = addresses else {
        target.int(0)?;
        return Ok(0);
    };
    let net = Snapshot::new(vm, addresses)?;
    target.int(ID)?;
    target.int(vm.int(&net.info, "getType", "()I", &[])?)?;
    for value in [&net.network, &net.info, &net.caps, &net.link] {
        target.item(value)?
    }
    template(target, Some(&net), &one, &two)?;
    let routes = vm.object(&net.link, "getRoutes", "()Ljava/util/List;", &[])?;
    vm.int(&routes, "size", "()I", &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unique_guest_routes() {
        assert_eq!(targets("10.0.2.20,10.0.2.21").unwrap().len(), 2);
        for s in [
            "",
            "10.0.2.15",
            "127.0.0.1",
            "10.0.2.20,10.0.2.20",
            "0.0.0.0",
            "255.255.255.255",
        ] {
            assert!(targets(s).is_err())
        }
    }
}
