//! tests: J23010 local-close-throws
//! tests: J23010 anonymous-local-base
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=f07b142db8248289 compiler.warn.try.resource.can.throw.interrupted.exc@10:25 compiler.warn.try.resource.throws.interrupted.exc@12:38
class ReceiverClose implements AutoCloseable {
    public void close(ReceiverClose this) {}
    void f() {
        class Base implements AutoCloseable {
//~^ J23010 local-close-throws
            public void close() throws Exception {}
        }
        Object resource = new Base() {};
//~^ J23010 anonymous-local-base
    }
}
