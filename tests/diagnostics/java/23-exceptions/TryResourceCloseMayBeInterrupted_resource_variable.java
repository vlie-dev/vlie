//! xlint: try
//! verdict: javac 25.0.5 accept h=09328632dc45d4f2 compiler.warn.try.resource.throws.interrupted.exc@4:12 compiler.warn.try.resource.throws.interrupted.exc@8:12 compiler.warn.try.resource.throws.interrupted.exc@12:21 compiler.warn.try.resource.throws.interrupted.exc@12:43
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
