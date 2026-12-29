//! verdict: javac 27.0.1.1 reject h=63f4b60bbd93df0f compiler.err.type.found.req(compiler.misc.type.req.ref,-)@4:9
class Locks {
    void f(int n) {
        synchronized (n) {
//                    ^ J08011 primitive-lock
        }
    }
}
