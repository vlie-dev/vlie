//! tests: J32001 lock-of-identity-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c1b3f4e1e849d13f
class Locks {
    private final Object lock = new Object();

    void run(Number count, String text, StringBuilder buffer) {
        synchronized (lock) {
        }
        synchronized (count) {
        }
        synchronized (text) {
        }
        synchronized (buffer) {
        }
    }
}
