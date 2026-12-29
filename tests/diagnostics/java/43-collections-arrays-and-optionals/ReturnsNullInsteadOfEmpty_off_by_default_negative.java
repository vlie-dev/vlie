//! tests: J43002 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a4cf7ecd7dfadf73
import java.util.List;
import java.util.Map;

interface Names {
    List<String> names();
}

class ReturnsNullInsteadOfEmpty {
    int[] array(boolean b) {
        if (b) {
            return null;
        }
        return new int[0];
    }

    List<String> list() {
        return null;
    }

    Map<String, Integer> map() {
        return null;
    }

    List<String> conditional(boolean b, List<String> other) {
        return b ? null : other;
    }

    List<String> parenthesized() {
        return (null);
    }

    List<String> cast() {
        return (List<String>) null;
    }

    List<String> switched(int i, List<String> other) {
        return switch (i) {
            case 0 -> null;
            case 1 -> {
                yield null;
            }
            default -> other;
        };
    }

    String cStyle()[] {
        return null;
    }

    // An override of a method this project declares answers to its contract.
    static class Implementation implements Names {
        @Override
        public List<String> names() {
            return null;
        }
    }
}
