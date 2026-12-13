package org.bndroid.relay;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import android.widget.Button;
import android.widget.EditText;
import android.widget.TextView;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;

/** A plain Android client. The server owns the message and issues each receipt. */
public final class MessageActivity extends Activity {
    private EditText draft;
    private Button send, fetch;
    private TextView latest, status, receipt;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(R.layout.message);
        draft = findViewById(R.id.draft);
        draft.setShowSoftInputOnFocus(false);
        draft.setSelection(draft.length());
        status = findViewById(R.id.status);
        latest = findViewById(R.id.latest);
        receipt = findViewById(R.id.receipt);
        send = findViewById(R.id.send);
        fetch = findViewById(R.id.fetch);
        send.setOnClickListener(v -> request(draft.getText().toString().trim()));
        fetch.setOnClickListener(v -> request(null));
    }

    private void request(String message) {
        if (message != null && message.isEmpty()) {
            status.setText("请先输入留言");
            return;
        }
        send.setEnabled(false);
        fetch.setEnabled(false);
        status.setText(message == null ? "正在读回…" : "正在发送…");
        new Thread(() -> {
            try {
                String reply = exchange(message);
                int split = reply.indexOf('\n');
                if (split < 1 || !reply.substring(0, split).matches("[0-9a-f]{8}"))
                    throw new IOException("Invalid receipt");
                runOnUiThread(() -> {
                    if (!finishRequest()) return;
                    receipt.setText("回执  " + reply.substring(0, split));
                    if (message == null) {
                        latest.setText(reply.substring(split + 1));
                        status.setText("已从服务器读回");
                    } else {
                        latest.setText("点击「读回」查看");
                        status.setText("已发送到本机服务");
                    }
                });
            } catch (IOException | RuntimeException e) {
                Log.e("bndroid-relay", "Request failed", e);
                runOnUiThread(() -> {
                    if (finishRequest()) status.setText("连接失败，请检查本机服务后重试");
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

    private static String exchange(String message) throws IOException {
        URL endpoint = new URL("http://10.0.2.2:8080/message");
        HttpURLConnection client = (HttpURLConnection) endpoint.openConnection();
        try {
            client.setConnectTimeout(8000);
            client.setReadTimeout(8000);
            client.setUseCaches(false);
            client.setInstanceFollowRedirects(false);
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
            if (client.getResponseCode() != HttpURLConnection.HTTP_OK)
                throw new IOException("HTTP " + client.getResponseCode());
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
