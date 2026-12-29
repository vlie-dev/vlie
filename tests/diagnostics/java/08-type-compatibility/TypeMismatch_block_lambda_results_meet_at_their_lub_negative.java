//! tests: J08001 block-lambda-results-meet-at-their-lub
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f516e348875fe855
// A block lambda's results bound its return type each from below: `null`
// beside a `Registrar` gives `Registrar`, and two subclasses give their
// least upper bound, so the stream's element is no `void` (micronaut's
// `TimeConverterRegistrarTest`, whose stream element type is raw).
import java.lang.reflect.Field;
import java.util.List;
import java.util.Map;
import java.util.Objects;

class LambdaResults {
    interface Conv<S, T> {}

    static class Registrar {}

    static class Sub1 extends Registrar {}

    static class Sub2 extends Registrar {}

    @SuppressWarnings("rawtypes")
    Registrar find(Map<?, Conv> converters) {
        return converters.values().stream()
                .map(v -> {
                    try {
                        for (Field f : v.getClass().getDeclaredFields()) {
                            Object value = f.get(v);
                            if (value instanceof Registrar) {
                                return (Registrar) value;
                            }
                        }
                        return null;
                    } catch (IllegalAccessException e) {
                        throw new RuntimeException(e);
                    }
                })
                .filter(Objects::nonNull)
                .findFirst()
                .orElse(null);
    }

    Registrar either(List<String> names) {
        return names.stream()
                .map(v -> {
                    if (v.isEmpty()) {
                        return new Sub1();
                    }
                    return new Sub2();
                })
                .findFirst()
                .orElse(null);
    }
}
