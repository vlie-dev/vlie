//! tests: J30001 lint-none-turns-the-default-off
//! options: -Xlint:none
//! expect: none
//! verdict: javac 25.0.5 accept h=e7f2d5ae28c36256
class Workers {
    void stop(Thread thread) {
        thread.stop();
        Runtime.getRuntime().runFinalization();
    }
}
