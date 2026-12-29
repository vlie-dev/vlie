//! tests: J27015 restricted-name-as-an-expression-type
//! release: 9
//! verdict: javac 27.0.1.1 accept h=ff9feb078476807f compiler.warn.restricted.type.not.allowed@7:7 compiler.warn.restricted.type.not.allowed@12:15 compiler.warn.restricted.type.not.allowed@14:43 compiler.warn.restricted.type.not.allowed@16:40 compiler.warn.restricted.type.not.allowed@18:42 compiler.warn.restricted.type.not.allowed@20:17
import java.util.ArrayList;
import java.util.function.Supplier;

class var {}
//~^ J27015 type-declared-with-restricted-name

class Expressions {
    Object make(Object[] values) {
        var[] one = new var[1];
        //~^ J27015 restricted-name-as-an-expression-type
        Supplier<Object> list = ArrayList<var>::new;
        //~^ J27015 restricted-name-as-an-expression-type
        Object created = new ArrayList<var>();
        //~^ J27015 restricted-name-as-an-expression-type
        boolean test = values instanceof var[];
        //~^ J27015 restricted-name-as-an-expression-type
        return (var[]) values;
        //~^ J27015 restricted-name-as-an-expression-type
    }
}
