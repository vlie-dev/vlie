//! release: 25
//! xlint: try
//! verdict: javac 25.0.5 accept h=4b158958f6bdf411 compiler.warn.try.resource.throws.interrupted.exc@4:1 compiler.warn.try.resource.throws.interrupted.exc@8:1
class R implements AutoCloseable {
//~^ J23010 close-throws-interrupted
    public void close() throws InterruptedException {}
}
interface I extends AutoCloseable {
//~^ J23010 close-throws-exception
    void close() throws Exception;
}
