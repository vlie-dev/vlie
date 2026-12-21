import java.util.function.BiFunction;
import java.util.function.Function;

class DiamondLambdaArgument {
    void register(Registry registry) {
        registry.add(Bar.class, new Reader<>(Bar.class, (p, context) -> Bar.of(p.text())));
        registry.add(Bar.class, new Reader<>(Bar.class, s -> Bar.of(s.trim())));
    }
}

class Bar {
    static Bar of(String s) { return null; }
}

class Parser {
    String text() { return null; }
}

class Context {}

abstract class Deserializer<T> {}

class Reader<T> extends Deserializer<T> {
    Reader(Class<T> type, BiFunction<Parser, Context, T> function) {}
    Reader(Class<T> type, Function<String, T> function) {}
}

class Registry {
    <T> void add(Class<T> type, Deserializer<? extends T> deserializer) {}
}
