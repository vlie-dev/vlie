//! tests: J13004 substituted-generic-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=945b57a1e432cb89
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

abstract class Source<T> {
    abstract List<T> items();

    abstract List<? extends Number> numbers();

    abstract Map<String, T> index();

    abstract List<String> raw();

    abstract T[] array();
}

class Strings extends Source<String> {
    List<String> items() {
        return null;
    }

    ArrayList<Integer> numbers() {
        return null;
    }

    Map<String, String> index() {
        return null;
    }

    @SuppressWarnings("rawtypes")
    List raw() {
        return null;
    }

    String[] array() {
        return null;
    }
}

abstract class Forward<U> extends Source<U> {
    abstract List<U> items();
}

interface Value<T> {
    T get();
}

final class Lazy<T> implements Value<T> {
    public T get() {
        return null;
    }
}
