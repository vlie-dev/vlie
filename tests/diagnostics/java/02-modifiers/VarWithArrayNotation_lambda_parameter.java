//! tests: J02003 lambda-parameter-brackets-after-name
//! verdict: javac 25.0.5 reject h=66ec4607ced33c9b compiler.err.restricted.type.not.allowed.array@6:54
import java.util.function.BiFunction;

class Lambdas {
    BiFunction<String[], String, String> pick = (var first[], var second) -> second;
//                                               ^^^^^^^^^^^ J02003 lambda-parameter-brackets-after-name
}
