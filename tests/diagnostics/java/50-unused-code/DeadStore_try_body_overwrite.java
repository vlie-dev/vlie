//! enable: J50003
//! verdict: javac 27.0.1.1 accept h=79af304fa6ce7657
// Nothing the `finally` reads leaves the `try` body with an exception, so
// the initializer is overwritten before any read.
class DeadStore_try_body_overwrite {
    int f() {
        try {
            int x = 0;
            //      ^ J50003 overwritten-before-read
            x = 1;
            return x;
        } finally {
        }
    }
}
