//! verdict: javac 27.0.1.1 reject h=cc9303dbef845c06 compiler.err.ref.ambiguous@19:9 compiler.err.ref.ambiguous@21:9
// An implicitly typed lambda as a switch expression's result is no more
// pertinent than the lambda alone, so both overloads apply and neither
// parameter is a subtype of the other: each call is ambiguous, as javac
// reports it.
import java.util.function.Function;
import java.util.function.ToIntFunction;

class ImplicitLambdaInSwitchResult {
    static String m(Function<String, Integer> function) {
        return "";
    }

    static int m(ToIntFunction<Integer> function) {
        return 0;
    }

    void use(int k) {
        m(switch (k) { default -> s -> 1; });
//      ^ J11006 implicit-lambda-in-switch-result
        m(switch (k) { default -> s -> s.length(); });
//      ^ J11006 implicit-lambda-in-switch-result
    }
}
