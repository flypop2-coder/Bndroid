import android.net.ConnectivityManager;
import android.net.IpPrefix;
import android.net.LinkAddress;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkInfo;
import android.net.NetworkRequest;
import android.net.RouteInfo;
import android.os.Bundle;
import android.os.Message;
import android.os.Parcel;
import android.os.Parcelable;

import java.lang.reflect.Constructor;
import java.net.InetAddress;
import java.util.Collections;

/** Encode Framework network snapshots and default-listener messages before the APK starts. */
final class NetworkStage {
    private static final String IFACE = "bntcp0";
    private static final int NET_ID = 100;
    private final Network network;
    private final NetworkInfo info;
    private final NetworkCapabilities capabilities;
    private final LinkProperties link = new LinkProperties();

    private NetworkStage(String addresses) throws Exception {
        network = Network.class.getConstructor(int.class).newInstance(NET_ID);
        int type = ConnectivityManager.class.getField("TYPE_TEST").getInt(null);
        info = new NetworkInfo(type, 0, "TEST", "");
        NetworkInfo.class.getMethod("setIsAvailable", boolean.class).invoke(info, true);
        info.setDetailedState(NetworkInfo.DetailedState.CONNECTED, null, null);
        Class<NetworkCapabilities> nc = NetworkCapabilities.class;
        capabilities = new NetworkCapabilities();
        nc.getMethod("addTransportType", int.class).invoke(capabilities, nc.getField("TRANSPORT_TEST").getInt(null));
        // The only routes are /32s. Do not claim unrestricted Internet, validation
        // or an unmetered uplink. There is no physical radio or public DNS server.
        for (int cap : new int[] {NetworkCapabilities.NET_CAPABILITY_FOREGROUND,
                NetworkCapabilities.NET_CAPABILITY_NOT_SUSPENDED, NetworkCapabilities.NET_CAPABILITY_NOT_ROAMING}) {
            nc.getMethod("addCapability", int.class).invoke(capabilities, cap);
        }
        link.setInterfaceName(IFACE);
        LinkAddress source = LinkAddress.class.getConstructor(InetAddress.class, int.class)
                .newInstance(ip("10.0.2.15"), 32);
        link.setLinkAddresses(Collections.singletonList(source));
        Constructor<RouteInfo> make = RouteInfo.class.getConstructor(IpPrefix.class, InetAddress.class, String.class);
        String[] targets = addresses.split(",", -1);
        if (targets.length > 16) throw new IllegalArgumentException("Too many virtual hosts");
        for (String target : targets) {
            InetAddress address = ip(target);
            if (address.equals(source.getAddress()) || address.isLoopbackAddress()
                    || !link.addRoute(make.newInstance(new IpPrefix(address, 32), null, IFACE)))
                throw new IllegalArgumentException("Invalid virtual host");
        }
    }

    private static InetAddress ip(String text) throws Exception {
        String[] octets = text.split("\\.", -1);
        if (octets.length != 4) throw new IllegalArgumentException("Expected IPv4");
        byte[] bytes = new byte[4];
        for (int i = 0; i < bytes.length; i++) bytes[i] = (byte) Integer.parseInt(octets[i]);
        InetAddress ip = InetAddress.getByAddress(bytes);
        if (!text.equals(ip.getHostAddress()) || bytes[0] == 0 || (bytes[0] & 255) >= 224)
            throw new IllegalArgumentException("Invalid virtual IPv4 address");
        return ip;
    }

    private void available(Parcel out, NetworkRequest request) throws Exception {
        Message message = Message.obtain();
        try {
            message.what = ConnectivityManager.class.getField("CALLBACK_AVAILABLE").getInt(null);
            Bundle data = new Bundle();
            for (Parcelable value : new Parcelable[] {request, network, capabilities, link})
                data.putParcelable(value.getClass().getSimpleName(), value);
            message.setData(data);
            out.writeTypedObject(message, 0);
        } finally {
            message.recycle();
        }
    }

    // Vary only requestId. Locate the field independently in the typed
    // NetworkRequest and inside IMessenger's Message with its nested Bundle.
    private static void template(Parcel out, NetworkStage net, NetworkRequest one, NetworkRequest two)
            throws Exception {
        Parcel first = Parcel.obtain(), second = Parcel.obtain();
        try {
            if (net == null) {
                first.writeTypedObject(one, 0);
                second.writeTypedObject(two, 0);
            } else {
                net.available(first, one);
                net.available(second, two);
            }
            if (first.dataSize() != second.dataSize() || first.hasFileDescriptors() || second.hasFileDescriptors())
                throw new IllegalStateException("Invalid network template");
            first.setDataPosition(0);
            second.setDataPosition(0);
            int slot = -1;
            while (first.dataAvail() != 0) {
                int a = first.readInt(), b = second.readInt();
                if (a == b) continue;
                if (slot >= 0 || a != 1 || b != 2)
                    throw new IllegalStateException("Ambiguous network request ID");
                slot = first.dataPosition() - 4;
            }
            if (slot < 4) throw new IllegalStateException("Missing network request ID");
            out.writeInt(slot);
            out.writeInt(first.dataSize());
            out.appendFrom(first, 0, first.dataSize());
        } finally {
            first.recycle();
            second.recycle();
        }
    }

    static int write(Parcel out, String addresses) throws Exception {
        Class<?> type = Class.forName("android.net.NetworkRequest$Type");
        Object track = type.getField("TRACK_DEFAULT").get(null);
        Constructor<NetworkRequest> create = NetworkRequest.class.getConstructor(
                NetworkCapabilities.class, int.class, int.class, type);
        NetworkCapabilities caps = new NetworkCapabilities();
        NetworkRequest one = create.newInstance(caps, -1, 1, track);
        NetworkRequest two = create.newInstance(caps, -1, 2, track);
        out.writeInt(((Enum<?>) track).ordinal());
        template(out, null, one, two);
        out.writeInt(addresses == null ? 0 : NET_ID);
        if (addresses == null) return 0;
        NetworkStage net = new NetworkStage(addresses);
        out.writeInt(net.info.getType());
        PackageStage.writeItem(out, net.network);
        PackageStage.writeItem(out, net.info);
        PackageStage.writeItem(out, net.capabilities);
        PackageStage.writeItem(out, net.link);
        template(out, net, one, two);
        return net.link.getRoutes().size();
    }
}
