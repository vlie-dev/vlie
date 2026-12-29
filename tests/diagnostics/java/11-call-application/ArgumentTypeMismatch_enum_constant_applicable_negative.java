//! tests: J11003 enum-constant-applicable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e147f5ffb8694613
import java.util.List;
import java.util.function.Supplier;

enum Level {
    LOW,
    MID(2),
    HIGH("high", 3),
    TOP(List.of("a", "b"), () -> "top"),
    SPECIAL(new Object() {
        @Override
        public String toString() {
            return "special";
        }
    }) {
        @Override
        String label() {
            return "special";
        }
    },
    VARIADIC(1, 2, 3, 4);

    Level() {
    }

    Level(int rank) {
    }

    Level(String name, int rank) {
    }

    Level(List<String> names, Supplier<String> label) {
    }

    Level(Object marker) {
    }

    Level(int first, int... rest) {
    }

    String label() {
        return name();
    }
}
