//! tests: J11003 object-member-reference-on-a-captured-element
//! expect: none
//! verdict: javac 27.0.1.1 accept h=efb7cd60f03acfb5
// The elements of a `Stream<?>` have the type of its capture, whose bound is
// `Object` as a type variable's without a declared bound is (JLS 4.4, 5.1.10),
// so an unbound reference to a method of `Object` finds it on either (JLS
// 15.13.1), whatever collects the results.
import java.util.List;
import java.util.Map;
import java.util.stream.Collectors;
import java.util.stream.Stream;

class CapturedElements {
    static <T> List<Class<?>> classesOf(List<T> values) {
        return values.stream().map(Object::getClass).collect(Collectors.toList());
    }

    static Stream<String> captured(Stream<?> values) {
        return values.map(Object::toString);
    }

    static Stream<Integer> bounded(Stream<? extends Number> values) {
        return values.map(Object::hashCode);
    }

    static <V> Map<String, List<V>> grouped(Stream<V> values) {
        return values.collect(Collectors.groupingBy(Object::toString));
    }
}
