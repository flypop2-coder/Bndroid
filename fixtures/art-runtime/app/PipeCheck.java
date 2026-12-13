package org.bndroid.counter;

import android.os.ParcelFileDescriptor;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructPollfd;
import android.util.Log;

import java.io.FileDescriptor;
import java.io.IOException;
import java.util.Arrays;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/** Verify real pipe endpoints, status packets and a bidirectional socket pair. */
final class PipeCheck {
    static void start() {
        // Android treats a blocking Os.poll as network activity under
        // StrictMode. Never block the application Looper on descriptor I/O.
        new Thread(() -> {
            try {
                pipe();
                errorStatus();
                duplex();
                Log.i("bndroid-counter", "COUNTER_PIPE_OK bytes=6 eof=1 poll=1 error=1 duplex=1");
            } catch (Exception error) {
                Log.e("bndroid-counter", "COUNTER_PIPE_FAILED", error);
                throw new IllegalStateException("Local descriptor transport failed", error);
            }
        }, "CounterLocalIO").start();
    }

    private static void pipe() throws Exception {
        ParcelFileDescriptor[] pair = ParcelFileDescriptor.createPipe();
        try (ParcelFileDescriptor reader = pair[0]; ParcelFileDescriptor writer = pair[1]) {
            FileDescriptor in = reader.getFileDescriptor();
            FileDescriptor out = writer.getFileDescriptor();
            if (!OsConstants.S_ISFIFO(Os.fstat(in).st_mode) || Os.fstat(in).st_ino != Os.fstat(out).st_ino
                    || Os.fcntlInt(in, OsConstants.F_GETFD, 0) != OsConstants.FD_CLOEXEC)
                throw new IOException("Missing pipe identity");
            StructPollfd watch = new StructPollfd();
            watch.fd = in;
            watch.events = (short)OsConstants.POLLIN;
            if (Os.poll(new StructPollfd[] {watch}, 0) != 0) throw new IOException("Empty pipe readable");
            Os.fcntlInt(in, OsConstants.F_SETFL, OsConstants.O_NONBLOCK);
            try {
                Os.read(in, new byte[1], 0, 1);
                throw new IOException("Empty nonblocking pipe");
            } catch (ErrnoException expected) {
                if (expected.errno != OsConstants.EAGAIN) throw expected;
            }
            Os.fcntlInt(in, OsConstants.F_SETFL, 0);
            FutureTask<Integer> producer = new FutureTask<>(() -> {
                Thread.sleep(25);
                return Os.writev(out, new Object[] {new byte[] {2, 3}, new byte[] {5, 7, 11, 13}},
                        new int[] {0, 0}, new int[] {2, 4});
            });
            new Thread(producer, "CounterPipe").start();
            if (Os.poll(new StructPollfd[] {watch}, 5000) != 1 || (watch.revents & OsConstants.POLLIN) == 0
                    || producer.get(5, TimeUnit.SECONDS) != 6)
                throw new IOException("Pipe wakeup failed");
            byte[] first = new byte[3], last = new byte[3];
            if (Os.readv(in, new Object[] {first, last}, new int[] {0, 0}, new int[] {3, 3}) != 6
                    || !Arrays.equals(first, new byte[] {2, 3, 5}) || !Arrays.equals(last, new byte[] {7, 11, 13}))
                throw new IOException("Gather/scatter round trip failed");
            try (ParcelFileDescriptor alias = ParcelFileDescriptor.dup(out)) {
                writer.close();
                if (Os.poll(new StructPollfd[] {watch}, 0) != 0) throw new IOException("Premature EOF");
            }
            if (Os.poll(new StructPollfd[] {watch}, 0) != 1 || (watch.revents & OsConstants.POLLHUP) == 0
                    || Os.read(in, first, 0, 1) != 0) throw new IOException("Missing EOF");
        }
    }

    private static void errorStatus() throws IOException {
        ParcelFileDescriptor[] pair = ParcelFileDescriptor.createReliablePipe();
        try (ParcelFileDescriptor reader = pair[0]; ParcelFileDescriptor writer = pair[1]) {
            if (!reader.canDetectErrors()) throw new IOException("No status channel");
            writer.closeWithError("counter-interrupted");
            try {
                reader.checkError();
            } catch (IOException error) {
                if (error.getMessage() != null && error.getMessage().contains("counter-interrupted")) return;
                throw error;
            }
            throw new IOException("Missing producer error");
        }
    }

    private static void duplex() throws IOException, ErrnoException {
        ParcelFileDescriptor[] pair = ParcelFileDescriptor.createSocketPair();
        try (ParcelFileDescriptor left = pair[0]; ParcelFileDescriptor right = pair[1]) {
            FileDescriptor a = left.getFileDescriptor(), b = right.getFileDescriptor();
            byte[] reply = new byte[1];
            if (Os.write(a, new byte[] {41}, 0, 1) != 1) throw new IOException("First write");
            Os.shutdown(a, OsConstants.SHUT_WR);
            if (Os.read(b, reply, 0, 1) != 1 || reply[0] != 41 || Os.read(b, reply, 0, 1) != 0
                    || Os.write(b, new byte[] {42}, 0, 1) != 1
                    || Os.read(a, reply, 0, 1) != 1 || reply[0] != 42)
                throw new IOException("Half-close broke the reply path");
        }
    }
}
