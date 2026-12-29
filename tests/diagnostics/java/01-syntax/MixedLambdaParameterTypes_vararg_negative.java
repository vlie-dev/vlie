//! tests: J01066 typed-with-vararg
//! expect: none
//! verdict: javac 27.0.1.1 accept h=564f6659ca716c69
// JLS 15.27.1: a lambda's last formal parameter may be variable arity, and
// that parameter has an array type in the body.
import java.util.function.BiFunction;

class C {
    interface Join {
        int join(String first, String... rest);
    }

    Join join = (String first, String... rest) -> rest.length + first.length();
    BiFunction<String, String[], Integer> head = (final String first, @Deprecated String... rest) -> rest[0].length();

    int use() {
        return join.join("a", "b", "c");
    }
}
