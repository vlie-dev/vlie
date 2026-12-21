//! release: 25
//! tests: J27014 every-feature-at-release-25
//! expect: none
//! verdict: javac 25.0.5 accept h=61d800ef77887335
import java.io.StringReader;
import java.util.function.BiFunction;

interface Helper {
    private int secret() { return 1; }
}

class Base {
    Base(int n) {}
}

class Gates extends Base {
    Gates(int n) {
        int m = n + 1;
        super(m);
    }

    @SafeVarargs
    private void all(java.util.List<String>... lists) {}

    BiFunction<String, String, String> join = (var a, var b) -> a + b;

    void resource(StringReader reader) throws Exception {
        try (reader) {
            reader.read();
        }
    }

    void cases(String s, int x) {
        switch (s) {
            case null -> {}
            default -> {}
        }
        switch (x) {
            case 1, 2:
                break;
            default:
                break;
        }
        enum Color { RED }
    }
}
