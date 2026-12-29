//! tests: J08001 bare-enum-constant
//! expect: none
//! verdict: javac 27.0.1.1 accept h=61228a61efff3db3
enum Color {
    RED {
        @Override
        Color next() {
            return GREEN;
        }
    },
    GREEN {
        @Override
        Color next() {
            Color c = RED;
            return c.next();
        }
    };

    abstract Color next();

    static final Color DEFAULT = RED;

    int rank() {
        Color c = GREEN;
        Enum<Color> asEnum = RED;
        Comparable<Color> comparable = GREEN;
        return c.ordinal() + RED.ordinal() + RED.compareTo(GREEN);
    }

    static String names() {
        return RED.name() + GREEN.next().name();
    }

    static class Nested {
        Color fromNested = GREEN;
    }
}
