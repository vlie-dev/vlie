//! enable: J43002
//! verdict: javac 25.0.5 accept h=194d33d6b524a32a
import java.util.List;
import java.util.Map;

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
}
