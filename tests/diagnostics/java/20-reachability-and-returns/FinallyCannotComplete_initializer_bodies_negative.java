//! tests: J20008 initializer-bodies-complete
//! xlint: finally
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4b3a26267538096e
class FinallyCompletesInInitializers {
    int count;

    Runnable field = () -> {
        try {
            count++;
        } finally {
            count--;
        }
    };

    {
        try {
            count++;
        } finally {
            count--;
        }
    }
}

enum Level {
    LOW(() -> {
        try {
            System.out.println();
        } finally {
            System.out.flush();
        }
    });

    Level(Runnable action) {}
}
