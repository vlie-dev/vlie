//! enable: J43002
//! verdict: javac 27.0.1.1 accept h=44d45e18275d4189
import java.util.List;
import java.util.Map;

interface Names {
    List<String> names();
}

class ReturnsNullInsteadOfEmpty {
    int[] array(boolean b) {
        if (b) {
            return null; //~ J43002 returns-null-for-container
        }
        return new int[0];
    }

    List<String> list() {
        return null; //~ J43002 returns-null-for-container
    }

    Map<String, Integer> map() {
        return null; //~ J43002 returns-null-for-container
    }

    List<String> conditional(boolean b, List<String> other) {
        return b ? null : other; //~ J43002 returns-null-for-container
    }

    List<String> parenthesized() {
        return (null); //~ J43002 returns-null-for-container
    }

    List<String> cast() {
        return (List<String>) null; //~ J43002 returns-null-for-container
    }

    List<String> switched(int i, List<String> other) {
        return switch (i) {
            case 0 -> null; //~ J43002 returns-null-for-container
            case 1 -> {
                yield null; //~ J43002 returns-null-for-container
            }
            default -> other;
        };
    }

    String cStyle()[] {
        return null; //~ J43002 returns-null-for-container
    }

    // An override of a method this project declares answers to its contract.
    static class Implementation implements Names {
        @Override
        public List<String> names() {
            return null; //~ J43002 returns-null-for-container
        }
    }
}
