//! tests: J22017 captured-constant-local
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c0a3716e20b914f1
// A `final` local with a constant initializer is a constant variable
// (JLS 4.12.4), and stays one inside the anonymous and local classes declared
// in its scope, so it is a constant case label there too.
interface Listener {
    void on(String name, int code);
}

class Headers {
    void listen() {
        final String host = "Host";
        final int ok = 200;
        Listener l = new Listener() {
            @Override
            public void on(String name, int code) {
                switch (name) {
                    case host -> {}
                    default -> {}
                }
                switch (code) {
                    case ok:
                        break;
                    default:
                        break;
                }
            }
        };
        class Local {
            boolean isHost(String name) {
                return switch (name) {
                    case host -> true;
                    default -> false;
                };
            }
        }
    }
}
