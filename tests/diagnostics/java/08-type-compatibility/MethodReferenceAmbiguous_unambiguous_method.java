//! tests: J08045 unambiguous-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=632db89665077dfb
import java.util.function.Function;

class MethodReferenceAmbiguousValid {
    Function<String, Integer> f = String::length;
}
