//! tests: J08047 accessible-method
//! expect: none
//! verdict: javac 25.0.5 accept h=33cfcad5d94c27fc
import java.util.function.Function;

class MethodReferenceInaccessibleValid {
    Function<Object, String> f = Object::toString;
}
