//! tests: J08026 matching-parameters
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e0d7ae806442ddc0
import java.util.List;
import java.util.function.BiFunction;
import java.util.function.Consumer;

class Targets {
    Consumer<Integer> declared = (Integer x) -> { };
    Consumer<List<String>> generic = (List<String> l) -> { };
    Consumer<Integer> inferred = (var x) -> { };
    BiFunction<String, Integer, String> two = (a, b) -> a + b;
    Consumer<? super Number> wildcard = (Number n) -> { };
}
