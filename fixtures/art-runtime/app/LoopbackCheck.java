package org.bndroid.counter;

import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.util.Log;

import java.io.FileDescriptor;
import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/** Two real java.net clients and listeners. Never use DNS or the host. */
final class LoopbackCheck {
    private static final int TIMEOUT = 12000;

    static void start() {
        new Thread(() -> {
            try {
                exchange(InetAddress.getByAddress(new byte[]{127, 0, 0, 1}));
                byte[] local = new byte[16];
                local[15] = 1;
                exchange(InetAddress.getByAddress(local));
                // A documentation-only address is unreachable in this namespace.
                FileDescriptor denied = Os.socket(OsConstants.AF_INET, OsConstants.SOCK_STREAM, 0);
                try {
                    Os.connect(denied, InetAddress.getByAddress(new byte[]{(byte)192, 0, 2, 1}), 19876);
                    throw new IOException("An external address was reachable");
                } catch (ErrnoException expected) {
                    if (expected.errno != OsConstants.ENETUNREACH) throw expected;
                } finally {
                    Os.close(denied);
                }
                Log.i("bndroid-counter", "COUNTER_LOOPBACK_OK ipv4=1 ipv6=1 eof=2 reply=42 external=0");
            } catch (Exception failure) {
                Log.e("bndroid-counter", "COUNTER_LOOPBACK_FAILED " + failure);
                throw new IllegalStateException("Local streams failed", failure);
            }
        }, "LoopbackCheck").start();
    }

    private static void exchange(InetAddress local) throws Exception {
        try (ServerSocket listener = new ServerSocket()) {
            listener.setReuseAddress(true);
            listener.setSoTimeout(TIMEOUT);
            listener.bind(new InetSocketAddress(local, 0), 2);
            int port = listener.getLocalPort();
            if (port < 1024 || !listener.getReuseAddress()) throw new IOException("Bind failed");
            FutureTask<Integer> service = new FutureTask<>(() -> {
                try (Socket peer = listener.accept()) {
                    peer.setSoTimeout(TIMEOUT);
                    if (!local.equals(peer.getInetAddress()) || peer.getLocalPort() != port)
                        throw new IOException("Accepted endpoint identity");
                    int request = peer.getInputStream().read();
                    if (request != 41 || peer.getInputStream().read() != -1)
                        throw new IOException("Missing request or EOF");
                    peer.getOutputStream().write(request + 1);
                    peer.shutdownOutput();
                    return peer.getPort();
                }
            });
            new Thread(service, "LocalReply").start();
            try (Socket client = new Socket()) {
                client.setTcpNoDelay(true);
                client.setSoTimeout(TIMEOUT);
                client.connect(new InetSocketAddress(local, port), TIMEOUT);
                if (!client.getTcpNoDelay() || client.getLocalPort() == port || !local.equals(client.getLocalAddress()))
                    throw new IOException("Client endpoint identity");
                client.getOutputStream().write(41);
                client.shutdownOutput();
                if (client.getInputStream().read() != 42 || client.getInputStream().read() != -1)
                    throw new IOException("Missing reply or EOF");
                if (service.get(TIMEOUT, TimeUnit.MILLISECONDS) != client.getLocalPort())
                    throw new IOException("Client source port");
            }
        }
    }
}
