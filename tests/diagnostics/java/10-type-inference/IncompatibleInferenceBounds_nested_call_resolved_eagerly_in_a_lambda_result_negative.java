//! tests: J10002 nested-call-resolved-eagerly-in-a-lambda-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4c9a1218420951b4
// A generic call whose return type is a bare inference variable is resolved
// before it meets its target when JLS 18.5.2.1's bullets say so: the target
// is primitive, or the variable has two lower bounds that are different
// parameterizations of one class. As a lambda's result and as a plain
// argument, `pick` and `id` are solved first and their capture then meets the
// target, so no bound of `U` contradicts another.
import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;
import java.util.function.ToLongFunction;

class NestedCallResolvedEagerlyInALambdaResult {
    static <T> T pick(T first, T second) {
        return first;
    }

    static <T> T id(T value) {
        return value;
    }

    static <U> int toLong(ToLongFunction<U> function, U input) {
        return 0;
    }

    static <U> int anyList(Function<U, List<?>> function, U input) {
        return 0;
    }

    static <U> int boundedList(Function<U, List<? extends Object>> function, U input) {
        return 0;
    }

    static <U> int size(List<U> list) {
        return list.size();
    }

    void use(ArrayList<String> strings, ArrayList<Integer> numbers) {
        int primitive = toLong(x -> pick(1, 2), "s");
        int single = toLong(x -> id(1), "s");
        int explicit = toLong((String x) -> id(x.length()), "s");
        int wildcard = anyList(x -> pick(strings, numbers), "s");
        int bounded = boundedList(x -> pick(strings, numbers), "s");
        int direct = size(pick(strings, numbers));
    }
}
