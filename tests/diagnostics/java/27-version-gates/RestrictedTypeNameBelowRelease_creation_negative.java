//! tests: J27015 created-or-literal-type-below-release-10
//! release: 9
//! verdict: javac 27.0.1.1 accept h=93aae30a9d364e04 compiler.warn.restricted.type.not.allowed@7:7
import java.util.function.IntFunction;
import java.util.function.Supplier;

class var extends RuntimeException {}
//~^ J27015 type-declared-with-restricted-name

class Creations {
    Object make() throws var {
        Object one = new var[1];
        Object grid = new var[1][2];
        Object listed = new var[] {};
        Object sized = new var[new var[0].length];
        Object made = new var();
        Class<?> literal = var[].class;
        Class<?> plain = var.class;
        Supplier<Object> constructor = var::new;
        IntFunction<Object> array = var[]::new;
        return one;
    }
}
