//! from: tika/EmbedTask.java
//! tests: J23003 subtype-rethrow
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8a2ae0a4953e19de
class SubtypeRethrow {
    static class Failure extends Exception {}
    static class Retry extends Failure {}
    void read() throws Failure {}

    void run() {
        try {
            try { read(); }
            catch (Retry retry) { throw retry; }
            catch (Failure other) {}
        } catch (Retry handled) {}
    }
}
