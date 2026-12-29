//! tests: J06005 inexact-constructor-reference-infers-class-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cd51d398a4aeb578
// `LinkedHashMap::new` is inexact, and it gives the class's type arguments
// fresh inference variables (JLS 15.13.1, 18.2.1), so `R` is a
// `LinkedHashMap` before the accumulator lambda is typed and `map.put`
// resolves (spring's `RuntimeHintsBeanFactoryInitializationAotProcessor`,
// `ExchangeResult`).
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

class InexactConstructorReferenceInfersClassTypeArguments {
    interface Registrar {}

    Map<Class<? extends Registrar>, Registrar> registrars(List<Registrar> registrars) {
        Map<Class<? extends Registrar>, Registrar> byType = registrars.stream()
                .collect(LinkedHashMap::new, (map, item) -> map.put(item.getClass(), item), Map::putAll);
        return byType;
    }

    void statement(List<String> names) {
        names.stream().collect(LinkedHashMap::new, (map, item) -> map.put(item, item), Map::putAll);
    }
}
