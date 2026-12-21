//! tests: J20008 finally-completes
//! expect: none
//! xlint: finally
//! verdict: javac 25.0.5 accept h=fc8bd03042964fc0
class Cleanup {
    int value() {
        try {
            return 1;
        } finally {
            System.out.println("done");
        }
    }
}
