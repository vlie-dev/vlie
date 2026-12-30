//! tests: J08001 lub-of-three-classes-through-an-intersection
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d9d454c7299a3dca
// The lub of three types is the lub of the first two's lub, an
// intersection, with the third (JLS 4.10.4): `List.of(field, constant,
// parameter)` holds `Record & Expression`, an `Expression` list.
import java.util.List;

interface Expression {
    record Constant(Object value) implements Expression {
    }
}

interface Variable extends Expression {
    record Field(String name) implements Variable {
    }

    record Parameter(String name) implements Variable {
    }
}

class Arguments {
    static List<? extends Expression> of(Variable.Field field, Expression.Constant constant, Variable.Parameter parameter) {
        return List.of(field, constant, parameter);
    }
}
