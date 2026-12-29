//! release: 25
//! tests: J30001 suppressed-or-not-for-removal
//! expect: none
//! verdict: javac 25.0.5 accept h=85cd28860a854159
class Workers {
    @SuppressWarnings("removal")
    void stop(Thread thread) {
        thread.stop();
    }

    void interrupt(Thread thread) {
        thread.interrupt();
    }
}
