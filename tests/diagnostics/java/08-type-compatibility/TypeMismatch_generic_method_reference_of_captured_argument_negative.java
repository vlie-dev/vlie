//! tests: J08001 generic-method-reference-of-captured-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ed1118f6403e8b03
// A reference to a generic method whose parameter takes a wildcard-typed
// value, `ServiceLoader::load` from a `Class<?>`, is applicable to the
// function type's own parameter, so `map` yields `ServiceLoader`s and the
// collected list meets the target (micronaut's `RuntimeBeanDefinition`'s
// `Arrays.stream(...).map(Argument::of).collect(toList())`).
import java.util.Arrays;
import java.util.List;
import java.util.ServiceLoader;
import java.util.stream.Collectors;

class GenericReference {
    List<ServiceLoader<?>> loaders(Class<?>[] types) {
        return Arrays.stream(types)
                .map(ServiceLoader::load)
                .collect(Collectors.toList());
    }

    List<ServiceLoader<? extends Number>> numbers(List<Class<? extends Number>> types) {
        return types.stream()
                .map(ServiceLoader::load)
                .collect(Collectors.toList());
    }
}
