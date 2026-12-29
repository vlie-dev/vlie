//! tests: J31001 local-serializable-class
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=bbace442312c74af compiler.warn.missing.SVUID@6:9 compiler.warn.missing.SVUID@14:13
class Holder {
    void run() {
        class Failure extends Exception {
        //~^ J31001 local-serializable-class
        }
        class Kept extends Exception {
            private static final long serialVersionUID = 1L;
        }
        Object anonymous = new Exception() {};
        Runnable r = () -> {
            class Nested implements java.io.Serializable {
            //~^ J31001 local-serializable-class
            }
        };
    }
}
