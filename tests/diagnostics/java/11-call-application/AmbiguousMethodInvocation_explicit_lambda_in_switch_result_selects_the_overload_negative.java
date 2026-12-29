//! tests: J11006 explicit-lambda-in-switch-result-selects-the-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3ad606756b0f51d2
// The switch expression's result is an explicitly typed lambda, checked
// against each candidate's parameter: `(String s) -> 1` fits
// `Function<String, Integer>` and not `ToIntFunction<Integer>`, so only the
// first applies, as for the same lambda passed directly (JLS 15.12.2.1,
// 15.28.1).
import java.util.function.Function;
import java.util.function.ToIntFunction;

class ExplicitLambdaInSwitchResultSelectsTheOverload {
    static String m(Function<String, Integer> function) {
        return "";
    }

    static int m(ToIntFunction<Integer> function) {
        return 0;
    }

    void use(int k, boolean flag) {
        String a = m(switch (k) {
            default -> (String s) -> 1;
        });
        String b = m(switch (k) {
            case 0 -> (String s) -> 1;
            default -> (String s) -> s.length();
        });
        String c = m(flag ? (String s) -> 1 : (String s) -> 2);
        String d = m((String s) -> 1);
    }
}
