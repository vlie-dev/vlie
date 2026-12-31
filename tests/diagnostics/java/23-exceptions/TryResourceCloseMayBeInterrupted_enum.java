//! release: 25
//! xlint: try
//! verdict: javac 25.0.5 accept h=4c894cce564ab9b5 compiler.warn.try.resource.throws.interrupted.exc@4:1
enum Example implements AutoCloseable {
//~^ J23010 close-throws-interrupted
    ;
    public void close() throws InterruptedException {}
}
