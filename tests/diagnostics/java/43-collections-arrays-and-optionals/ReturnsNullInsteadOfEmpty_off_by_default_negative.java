//! tests: J43002 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=dc5dc6d49a2aad3a
import java.util.List;
import java.util.Map;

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
}
