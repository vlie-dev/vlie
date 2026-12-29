//! tests: J08011 reference-lock
//! verdict: javac 27.0.1.1 accept h=a6f6917ea6138e05 compiler.warn.attempt.to.synchronize.on.instance.of.value.based.class@5:9
class Locks {
    void f(Integer n, Object o) {
        synchronized (n) {
        //~^ J32001 lock-of-value-based-type
        }
        synchronized (o) {
        }
    }
}
