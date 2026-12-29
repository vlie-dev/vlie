//! tests: J30002 anonymous-class-field-argument
//! xlint: deprecation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0c47283a250e1788
// ===== file: lib/Response.java =====
package lib;

public class Response {
    @Deprecated
    public Response(int version, boolean validate, boolean single) {}

    public Response(int version, Headers headers, Headers trailing) {}

    public int version() { return 0; }

    public Headers headers() { return null; }

    public Headers trailing() { return null; }
}
// ===== file: lib/Headers.java =====
package lib;

public class Headers {}
// ===== file: app/Server.java =====
package app;

import lib.Response;

abstract class Initializer<C> {
    abstract void init(C channel);
}

abstract class Handler {
    abstract void read(Object message);
}

class Server {
    Object start() {
        return new Initializer<>() {
            Response response;

            @Override
            void init(Object channel) {
                Handler handler = new Handler() {
                    @Override
                    void read(Object message) {
                        Object copy = new Response(
                            response.version(), response.headers(), response.trailing());
                    }
                };
            }
        };
    }
}
