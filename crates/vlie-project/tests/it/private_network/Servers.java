// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpsConfigurator;
import com.sun.net.httpserver.HttpsServer;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyStore;
import java.util.Base64;
import java.util.concurrent.Executors;
import javax.net.ssl.KeyManagerFactory;
import javax.net.ssl.SSLContext;

/**
 * A proxy that needs a password, and behind it an HTTPS repository that needs
 * credentials: {@code java Servers.java <repository> <keystore> <store password>
 * <proxy user:password> <repository user:password> <host>}. Prints the proxy's
 * port and ends when its standard input closes.
 */
public class Servers {
    public static void main(String[] args) throws Exception {
        Path repository = Path.of(args[0]);
        char[] storePassword = args[2].toCharArray();
        String proxyLogin = basic(args[3]);
        String repositoryLogin = basic(args[4]);
        String host = args[5];

        KeyStore store = KeyStore.getInstance("PKCS12");
        try (InputStream in = Files.newInputStream(Path.of(args[1]))) {
            store.load(in, storePassword);
        }
        KeyManagerFactory keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm());
        keys.init(store, storePassword);
        SSLContext tls = SSLContext.getInstance("TLS");
        tls.init(keys.getKeyManagers(), null, null);

        InetAddress loopback = InetAddress.getLoopbackAddress();
        HttpsServer server = HttpsServer.create(new InetSocketAddress(loopback, 0), 0);
        server.setHttpsConfigurator(new HttpsConfigurator(tls));
        server.createContext("/", exchange -> serve(exchange, repository, repositoryLogin));
        server.setExecutor(Executors.newCachedThreadPool());
        server.start();

        ServerSocket proxy = new ServerSocket(0, 64, loopback);
        Thread accept = new Thread(() -> {
            while (true) {
                try {
                    Socket client = proxy.accept();
                    new Thread(() -> tunnel(client, proxyLogin, host, server.getAddress().getPort())).start();
                } catch (IOException e) {
                    return;
                }
            }
        });
        accept.setDaemon(true);
        accept.start();
        System.out.println(proxy.getLocalPort());
        System.out.flush();
        System.in.readAllBytes();
        System.exit(0);
    }

    static String basic(String login) {
        return "Basic " + Base64.getEncoder().encodeToString(login.getBytes(StandardCharsets.UTF_8));
    }

    static void serve(HttpExchange exchange, Path repository, String login) throws IOException {
        try (exchange) {
            if (!login.equals(exchange.getRequestHeaders().getFirst("Authorization"))) {
                exchange.getResponseHeaders().set("WWW-Authenticate", "Basic realm=\"private\"");
                exchange.sendResponseHeaders(401, -1);
                return;
            }
            Path file = repository.resolve(exchange.getRequestURI().getPath().substring(1)).normalize();
            if (!file.startsWith(repository) || !Files.isRegularFile(file)) {
                exchange.sendResponseHeaders(404, -1);
                return;
            }
            byte[] bytes = Files.readAllBytes(file);
            if (exchange.getRequestMethod().equals("HEAD")) {
                exchange.sendResponseHeaders(200, -1);
                return;
            }
            exchange.sendResponseHeaders(200, bytes.length);
            exchange.getResponseBody().write(bytes);
        }
    }

    /** Answers one CONNECT: the private host goes to the repository, any other where it says. */
    static void tunnel(Socket client, String login, String host, int repositoryPort) {
        try (client) {
            InputStream in = client.getInputStream();
            OutputStream out = client.getOutputStream();
            while (true) {
                String request = line(in);
                if (request == null) {
                    return;
                }
                boolean authorized = false;
                for (String header = line(in); header != null && !header.isEmpty(); header = line(in)) {
                    int colon = header.indexOf(':');
                    if (colon > 0 && header.substring(0, colon).equalsIgnoreCase("Proxy-Authorization")) {
                        authorized = login.equals(header.substring(colon + 1).trim());
                    }
                }
                if (!authorized) {
                    reply(out, "407 Proxy Authentication Required\r\n"
                            + "Proxy-Authenticate: Basic realm=\"proxy\"\r\nContent-Length: 0");
                    continue;
                }
                String[] parts = request.split(" ");
                if (!parts[0].equals("CONNECT")) {
                    reply(out, "405 Method Not Allowed\r\nContent-Length: 0");
                    continue;
                }
                String[] target = parts[1].split(":");
                boolean mine = target[0].equals(host);
                try (Socket server = new Socket(
                        mine ? InetAddress.getLoopbackAddress().getHostAddress() : target[0],
                        mine ? repositoryPort : Integer.parseInt(target[1]))) {
                    reply(out, "200 Connection Established");
                    Thread up = new Thread(() -> pump(client, server));
                    up.start();
                    pump(server, client);
                    up.join();
                }
                return;
            }
        } catch (IOException | InterruptedException e) {
            // A client that leaves ends its tunnel.
        }
    }

    static void reply(OutputStream out, String head) throws IOException {
        out.write(("HTTP/1.1 " + head + "\r\n\r\n").getBytes(StandardCharsets.US_ASCII));
        out.flush();
    }

    static String line(InputStream in) throws IOException {
        StringBuilder line = new StringBuilder();
        for (int next = in.read(); next != '\n'; next = in.read()) {
            if (next < 0) {
                return null;
            }
            if (next != '\r') {
                line.append((char) next);
            }
        }
        return line.toString();
    }

    static void pump(Socket from, Socket to) {
        try {
            from.getInputStream().transferTo(to.getOutputStream());
        } catch (IOException e) {
            // Either end closing ends the tunnel.
        }
        try {
            to.shutdownOutput();
        } catch (IOException e) {
            // It is closed already.
        }
    }
}
