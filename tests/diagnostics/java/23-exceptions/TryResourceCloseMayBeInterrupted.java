//! xlint: try
//! verdict: javac 25.0.5 accept h=688da30c0548cdf7 compiler.warn.try.resource.throws.interrupted.exc@3:1 compiler.warn.try.resource.throws.interrupted.exc@7:1
class R implements AutoCloseable {
//~^ J23010 close-throws-interrupted
    public void close() throws InterruptedException {}
}
interface I extends AutoCloseable {
//~^ J23010 close-throws-exception
    void close() throws Exception;
}
