//! tests: J23010 intersection-close-throws-exception
//! xlint: try
//! verdict: javac 25.0.5 accept h=8210b6320c55e4b7 compiler.warn.try.resource.throws.interrupted.exc@7:15 compiler.warn.try.resource.throws.interrupted.exc@9:6 compiler.warn.try.resource.throws.interrupted.exc@14:16
// An intersection whose most specific `close()` is `AutoCloseable`'s,
// which throws `Exception`: a method's and a class's type parameter, as
// guava's `ClosingFuture` declares them, and an intersection cast.
class Closing<T extends Object & AutoCloseable> {
//~^ J23010 intersection-close-throws-exception
    <C extends Object & AutoCloseable> C eventuallyClose(C closeable) {
    //~^ J23010 intersection-close-throws-exception
        return closeable;
    }

    Object o = (Object & AutoCloseable) null;
    //~^ J23010 intersection-close-throws-exception
}
