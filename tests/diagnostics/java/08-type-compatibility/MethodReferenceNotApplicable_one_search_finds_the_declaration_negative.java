//! tests: J08010 one-search-finds-the-declaration
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5fe8bec35982228b
import java.util.function.Function;
import java.util.function.IntFunction;
import java.util.function.Supplier;

class OneSearch {
    void use(Integer boxed) {
        IntFunction<String> primitive = Integer::toString;
        Supplier<String> bound = boxed::toString;
        Function<Object, String> instance = Object::toString;
    }
}
