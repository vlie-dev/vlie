//! tests: J20008 finally-ends-abruptly
//! xlint: finally
//! verdict: javac 27.0.1.1 accept h=f27caf03b7ea1f5e compiler.warn.finally.cannot.complete@10:9 compiler.warn.finally.cannot.complete@20:13
class Cleanup {
    int value() {
        try {
            return 1;
        } finally {
            throw new IllegalStateException();
        }
        //~^ J20008 finally-ends-abruptly
    }

    int loop() {
        while (x()) {
            try {
                x();
            } finally {
                break;
            }
            //~^ J20008 finally-ends-abruptly
        }
        return 0;
    }

    boolean x() {
        return true;
    }
}
