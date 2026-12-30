//! release: 25
//! xlint: try
//! verdict: javac 25.0.5 accept h=86fe214ed85291a6 compiler.warn.try.resource.throws.interrupted.exc@5:12 compiler.warn.try.resource.throws.interrupted.exc@9:12 compiler.warn.try.resource.throws.interrupted.exc@11:5 compiler.warn.try.resource.throws.interrupted.exc@15:40
class Inherited {
    static class Owner implements AutoCloseable {
//         ^ J23010 close-throws-exception
        public void close() throws Exception { }
    }
    static class Heir extends Owner { }
//         ^ J23010 inherited-close-throws-exception
    interface Plain extends AutoCloseable { }
//  ^ J23010 inherited-close-throws-exception

    void anonymous() {
        Object o = new AutoCloseable() { public void close() throws Exception { } };
//                                     ^ J23010 anonymous-class-close-throws-exception
    }
}
