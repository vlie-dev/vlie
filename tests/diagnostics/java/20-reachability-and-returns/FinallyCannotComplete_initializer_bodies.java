//! tests: J20008 initializer-bodies
//! xlint: finally
//! verdict: javac 27.0.1.1 accept h=2a28b5877dcfea0a compiler.warn.finally.cannot.complete@12:9 compiler.warn.finally.cannot.complete@22:13 compiler.warn.finally.cannot.complete@34:9
class FinallyInInitializers {
    int count;

    Runnable field = () -> {
        try {
            count++;
        } finally {
            return;
        }
        //~^ J20008 initializer-bodies
    };

    {
        if (count == 0) {
            try {
                count++;
            } finally {
                throw new IllegalStateException();
            }
            //~^ J20008 initializer-bodies
        }
    }
}

enum Mode {
    ON(() -> {
        try {
            System.out.println();
        } finally {
            return;
        }
        //~^ J20008 initializer-bodies
    });

    Mode(Runnable action) {}
}
