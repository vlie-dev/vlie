//! expect: none
//! verdict: javac 27.0.1.1 accept h=dafb3b1401806fa9
import java.util.function.BiFunction;

public class MethodReferenceSourceVarargCompletion {
    static String join(String head, String... rest) {
        return head;
    }

    static <T> T take2(BiFunction<String, String[], T> f) {
        return null;
    }

    void test() {
        String s = take2(MethodReferenceSourceVarargCompletion::join);
        Object keep = s;
    }
}
