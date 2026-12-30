//! tests: J20008 finally-completes
//! expect: none
//! xlint: finally
//! verdict: javac 27.0.1.1 accept h=fc8bd03042964fc0
class Cleanup {
    int value() {
        try {
            return 1;
        } finally {
            System.out.println("done");
        }
    }
}
