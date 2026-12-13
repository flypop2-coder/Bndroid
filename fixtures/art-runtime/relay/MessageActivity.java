package org.bndroid.relay;

import android.app.Activity;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkInfo;
import android.net.RouteInfo;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.net.TrafficStats;
import android.util.Log;
import android.widget.Button;
import android.widget.EditText;
import android.widget.TextView;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.UnknownHostException;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import javax.net.ssl.HttpsURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** A plain Android client. The server owns the message and issues each receipt. */
public final class MessageActivity extends Activity {
    private EditText draft;
    private Button send, fetch;
    private TextView latest, status, receipt, transport;
    private static final String HOST = "board.bndroid.test";
    private static final String READER = "read.bndroid.test";

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(R.layout.message);
        draft = findViewById(R.id.draft);
        draft.setShowSoftInputOnFocus(false);
        draft.setSelection(draft.length());
        status = findViewById(R.id.status);
        latest = findViewById(R.id.latest);
        receipt = findViewById(R.id.receipt);
        transport = findViewById(R.id.transport);
        send = findViewById(R.id.send);
        fetch = findViewById(R.id.fetch);
        send.setOnClickListener(v -> request(draft.getText().toString().trim()));
        fetch.setOnClickListener(v -> request(null));
    }

    private void request(String message) {
        if (message != null && message.isEmpty()) {
            status.setText(getString(R.string.empty));
            return;
        }
        send.setEnabled(false);
        fetch.setEnabled(false);
        status.setText(message == null ? getString(R.string.loading) : getString(R.string.sending));
        new Thread(() -> {
            try {
                int anchors = systemRoots();
                Network network = connectedService();
                String reply = exchange(message, network);
                Log.i("bndroid-relay", "ANDROID_CA_STORE count=" + anchors);
                int uid = android.os.Process.myUid();
                long rx = TrafficStats.getUidRxBytes(uid);
                long tx = TrafficStats.getUidTxBytes(uid);
                Log.i("bndroid-relay", "TRAFFIC uid=" + uid + " rx=" + rx + " tx=" + tx
                        + " total_rx=" + TrafficStats.getTotalRxBytes()
                        + " total_tx=" + TrafficStats.getTotalTxBytes());
                int split = reply.indexOf('\n');
                if (split < 1 || !reply.substring(0, split).matches("[0-9a-f]{8}"))
                    throw new IOException("Invalid receipt");
                runOnUiThread(() -> {
                    if (!finishRequest()) return;
                    transport.setText((message == null ? HOST + "  →  " + READER : HOST)
                            + "\n" + getString(R.string.traffic, tx, rx, anchors));
                    receipt.setText(getString(R.string.receipt, reply.substring(0, split)));
                    if (message == null) {
                        latest.setText(reply.substring(split + 1));
                        status.setText(getString(R.string.received));
                    } else {
                        latest.setText(getString(R.string.tap));
                        status.setText(getString(R.string.sent));
                    }
                });
            } catch (IOException | GeneralSecurityException | RuntimeException e) {
                Log.e("bndroid-relay", "Request failed", e);
                runOnUiThread(() -> {
                    if (finishRequest()) status.setText(getString(R.string.failed));
                });
            }
        }, "MessageClient").start();
    }

    private boolean finishRequest() {
        if (isDestroyed() || isFinishing()) return false;
        send.setEnabled(true);
        fetch.setEnabled(true);
        return true;
    }

    private static int systemRoots() throws GeneralSecurityException, IOException {
        // The ephemeral board CA belongs to the app's domain policy only.
        KeyStore store = KeyStore.getInstance("AndroidCAStore");
        store.load(null);
        int count = store.size();
        if (count == 0) throw new IOException("Empty system certificate store");
        try {
            InetAddress.getByName("other.bndroid.test");
            throw new IOException("Unexpected resolver answer");
        } catch (UnknownHostException expected) {
            // This name is outside the mapping.
        }
        return count;
    }

    private static final class Listener extends ConnectivityManager.NetworkCallback {
        final CountDownLatch ready = new CountDownLatch(1);
        Network available;
        NetworkCapabilities caps;
        LinkProperties link;

        @Override public void onAvailable(Network network) {
            available = network;
        }

        @Override public void onCapabilitiesChanged(Network network, NetworkCapabilities value) {
            if (network.equals(available)) caps = value;
        }

        @Override public void onLinkPropertiesChanged(Network network, LinkProperties value) {
            if (network.equals(available) && caps != null) link = value;
        }

        @Override public void onBlockedStatusChanged(Network network, boolean blocked) {
            if (!blocked && network.equals(available) && link != null) ready.countDown();
        }
    }

    // Exercise default-network callbacks twice across send/read. Keep the
    // main Looper free for Framework callback delivery and unregister on error.
    private Network connectedService() throws IOException {
        ConnectivityManager manager = getSystemService(ConnectivityManager.class);
        Listener listener = new Listener();
        manager.registerDefaultNetworkCallback(listener, new Handler(Looper.getMainLooper()));
        try {
            if (!listener.ready.await(8, TimeUnit.SECONDS))
                throw new IOException("Network callback timed out");
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
            throw new IOException("Interrupted while waiting for network", interrupted);
        } finally {
            manager.unregisterNetworkCallback(listener);
        }
        Network network = listener.available;
        Network[] all = manager.getAllNetworks();
        NetworkInfo legacy = manager.getActiveNetworkInfo();
        NetworkInfo byId = manager.getNetworkInfo(network);
        NetworkInfo[] infos = manager.getAllNetworkInfo();
        if (!network.equals(manager.getActiveNetwork()) || network.getNetworkHandle() == 0
                || all.length != 1 || !network.equals(all[0])
                || legacy == null || !legacy.isConnected() || !legacy.isAvailable()
                || byId == null || byId.getType() != legacy.getType() || !byId.isConnected()
                || infos.length != 1 || !infos[0].isConnected() || manager.getDefaultProxy() != null
                || !manager.isActiveNetworkMetered())
            throw new IOException("Inconsistent default network");
        NetworkCapabilities caps = manager.getNetworkCapabilities(network);
        LinkProperties link = manager.getLinkProperties(network);
        if (!listener.caps.equals(caps) || !listener.link.equals(link)
                || caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                || caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_SUSPENDED)
                || link.getInterfaceName() == null || link.getLinkAddresses().size() != 1
                || !link.getDnsServers().isEmpty())
            throw new IOException("Inconsistent virtual network properties");
        Set<InetAddress> hosts = new HashSet<>();
        for (RouteInfo route : link.getRoutes()) {
            if (route.isDefaultRoute() || route.getDestination().getPrefixLength() != 32
                    || !link.getInterfaceName().equals(route.getInterface()))
                throw new IOException("Expected host routes");
            hosts.add(route.getDestination().getAddress());
        }
        if (hosts.size() != 2 || !hosts.contains(network.getByName(HOST))
                || !hosts.contains(network.getByName(READER)))
            throw new IOException("Service name and network routes disagree");
        Log.i("bndroid-network", "AVAILABLE network=" + network + " interface=" + link.getInterfaceName()
                + " hosts=" + hosts.size() + " default=1 legacy=1 callbacks=4 validated=0");
        return network;
    }

    private static String exchange(String message, Network network) throws IOException {
        URL endpoint = new URL("https://" + HOST + "/message");
        HttpsURLConnection client = (HttpsURLConnection) (message == null
                ? network.openConnection(endpoint) : endpoint.openConnection());
        try {
            client.setConnectTimeout(8000);
            client.setReadTimeout(8000);
            client.setUseCaches(false);
            client.setInstanceFollowRedirects(message == null);
            client.setRequestProperty("Connection", "close");
            if (message != null) {
                byte[] body = message.getBytes(StandardCharsets.UTF_8);
                client.setRequestMethod("POST");
                client.setDoOutput(true);
                client.setRequestProperty("Content-Type", "text/plain; charset=utf-8");
                client.setFixedLengthStreamingMode(body.length);
                try (OutputStream out = client.getOutputStream()) {
                    out.write(body);
                }
            }
            if (client.getResponseCode() != HttpsURLConnection.HTTP_OK)
                throw new IOException("HTTP " + client.getResponseCode());
            String host = client.getURL().getHost();
            if (!(message == null ? READER : HOST).equals(host))
                throw new IOException("Unexpected reply host");
            Log.i("bndroid-relay", "HTTPS_OK method=" + client.getRequestMethod()
                    + " host=" + host + " cipher=" + client.getCipherSuite());
            try (InputStream in = client.getInputStream()) {
                ByteArrayOutputStream buffer = new ByteArrayOutputStream();
                byte[] chunk = new byte[1024];
                int n;
                while ((n = in.read(chunk)) != -1) {
                    if (buffer.size() + n > 4096) throw new IOException("Oversized reply");
                    buffer.write(chunk, 0, n);
                }
                return buffer.toString("UTF-8");
            }
        } finally {
            client.disconnect();
        }
    }
}
