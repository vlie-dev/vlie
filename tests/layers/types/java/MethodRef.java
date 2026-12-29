import java.util.function.Function;
class MethodRef {
    String apply(Object o) { return o.toString(); }
    Function<Object, String> ref() { return this::apply; }
}
