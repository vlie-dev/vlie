//! xlint: try
//! tests: J23010 effective-inherited-close
//! tests: J23010 substituted-inherited-close
//! tests: J23010 substituted-intersection-close
//! verdict: javac 27.0.1.1 accept h=0a1ceaac67b4aae5 compiler.warn.try.resource.can.throw.interrupted.exc@7:50 compiler.warn.try.resource.throws.interrupted.exc@15:14 compiler.warn.try.resource.throws.interrupted.exc@20:5 compiler.warn.try.resource.throws.interrupted.exc@23:53 compiler.warn.try.resource.throws.interrupted.exc@26:6
class EffectiveClose {
    interface Broad extends AutoCloseable { void close() throws Exception; }
//~^ J23010 effective-inherited-close
    interface Narrow extends AutoCloseable { void close(); }
    interface Generic<E extends Exception> extends AutoCloseable { void close() throws E; }
    abstract class Plain implements AutoCloseable {}
    abstract class First implements AutoCloseable, Narrow {}
    abstract class Second implements Narrow, Broad {}
    abstract class Third implements Broad, Narrow {}
    abstract class Heir implements Broad {}
//~^ J23010 effective-inherited-close
    static class Resource<E extends Exception> implements AutoCloseable {
        public void close() throws E {}
    }
    class Interrupt extends Resource<InterruptedException> {}
//~^ J23010 substituted-inherited-close
    class Safe extends Resource<RuntimeException> {}
    Object a = new Resource<InterruptedException>() {};
//~^ J23010 substituted-inherited-close
    Object b = new Resource<RuntimeException>() {};
    <T extends Object & Generic<InterruptedException>> void interrupt() {}
//~^ J23010 substituted-intersection-close
    <T extends Object & Generic<RuntimeException>> void safe() {}
    <T extends Object & AutoCloseable> void plain() {}
}
