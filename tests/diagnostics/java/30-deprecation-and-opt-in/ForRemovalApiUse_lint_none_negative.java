//! release: 25
//! tests: J30001 lint-none-turns-the-default-off
//! options: -Xlint:none
//! expect: none
//! verdict: javac 25.0.5 accept h=b413ed09b3230283
class Workers {
    void stop(Thread thread) {
        thread.stop();
        Runtime.getRuntime().runFinalization();
    }
}
