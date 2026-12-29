//! tests: J27016 created-or-literal-type-below-release-16
//! release: 13
//! verdict: javac 27.0.1.1 accept h=df21c2a2ac02167d compiler.warn.restricted.type.not.allowed.preview@6:7
import java.util.function.IntFunction;

class record extends RuntimeException {}
//~^ J27016 type-named-by-a-future-restricted-identifier

class Creations {
    Object make() throws record {
        Object all = new record[1];
        Object made = new record();
        Class<?> literal = record[].class;
        IntFunction<Object> array = record[]::new;
        return all;
    }
}
