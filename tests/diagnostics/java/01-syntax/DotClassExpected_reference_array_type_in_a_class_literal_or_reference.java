//! tests: J01089 reference-array-type-in-a-class-literal-or-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=81fbd1dfed615077
import java.util.function.IntFunction;

class Values {
    Class<?> literal = String[].class;
    Class<?> nested = java.lang.String[][].class;
    IntFunction<String[]> constructor = String[]::new;
    String[] values = { "a" };
    String first = values[0];
}
