//! tests: J27015 created-or-literal-type-below-release-10
//! release: 9
//! verdict: javac 27.0.1.1 accept h=b1fce6dcbaaba6fe compiler.warn.restricted.type.not.allowed@6:7
import java.util.function.Supplier;

class var<T> {}
//~^ J27015 type-declared-with-restricted-name

class RestrictedQualifier {
    Supplier<Object> factory = var<String>::new;
}
