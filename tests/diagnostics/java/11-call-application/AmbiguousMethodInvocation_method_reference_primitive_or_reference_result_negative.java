//! tests: J11006 method-reference-primitive-or-reference-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c949172fa89978b9
import java.lang.reflect.Method;
import java.util.List;
import java.util.Map;
import java.util.Set;

// spring's `MethodIntrospector.selectMethods`: of two unrelated functional
// interfaces, one returning `boolean` and one a type variable, an exact
// method reference takes the one whose result is what the referenced method
// declares, a primitive or a reference.
class Introspector {
    static <T> Map<Method, T> selectMethods(Class<?> targetType, MetadataLookup<T> lookup) {
        return null;
    }

    static Set<Method> selectMethods(Class<?> targetType, MethodFilter filter) {
        return null;
    }

    interface MetadataLookup<T> {
        T inspect(Method method);
    }

    interface MethodFilter {
        boolean matches(Method method);
    }
}

class Factory {
    private boolean isExchangeMethod(Method method) {
        return true;
    }

    private Boolean boxed(Method method) {
        return Boolean.TRUE;
    }

    List<String> create(Class<?> type) {
        Map<Method, Boolean> lookups = Introspector.selectMethods(type, this::boxed);
        return Introspector.selectMethods(type, this::isExchangeMethod).stream()
                .map(Method::getName)
                .toList();
    }
}
