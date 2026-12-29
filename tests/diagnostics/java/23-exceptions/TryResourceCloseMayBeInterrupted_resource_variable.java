//! release: 25
//! xlint: try
//! verdict: javac 25.0.5 accept h=992a311ba5342c41 compiler.warn.try.resource.throws.interrupted.exc@5:12 compiler.warn.try.resource.throws.interrupted.exc@9:12 compiler.warn.try.resource.throws.interrupted.exc@13:21 compiler.warn.try.resource.throws.interrupted.exc@13:43
class Resources {
    static class Sleepy implements AutoCloseable {
//         ^ J23010 close-throws-interrupted
        public void close() throws InterruptedException { }
    }
    static class Drowsy extends Sleepy { }
//         ^ J23010 inherited-close-throws-exception

    void use() throws Exception {
        try (Sleepy s = new Sleepy(); var d = new Drowsy()) {
//                  ^ J23010 resource-close-throws-interrupted
//                                        ^ J23010 resource-close-throws-interrupted
            s.hashCode();
            d.hashCode();
        }
    }
}
