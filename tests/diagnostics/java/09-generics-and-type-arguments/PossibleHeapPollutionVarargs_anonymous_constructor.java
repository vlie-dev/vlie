//! tests: J09015 anonymous-constructor-inherits-varargs
//! tests: J09015 enum-constant-body-inherits-varargs
//! tests: J09016 anonymous-creation-ignores-superclass-safevarargs
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=f814cf4b409d6eae compiler.warn.unchecked.generic.array.creation@23:18 compiler.warn.unchecked.varargs.non.reifiable.type@23:36 compiler.warn.unchecked.generic.array.creation@26:21 compiler.warn.unchecked.varargs.non.reifiable.type@26:47 compiler.warn.unchecked.varargs.non.reifiable.type@33:5 compiler.warn.unchecked.generic.array.creation@33:8
// An anonymous class's constructor takes the parameters of the superclass
// constructor its creation selects, read as members of the class, and no
// `@SafeVarargs`.
import java.util.ArrayList;
import java.util.List;

class Box<T> {
    @SafeVarargs
    Box(List<T>... lists) { }
}

class Plain<T> {
    @SafeVarargs
    Plain(T... values) { }
}

class Uses {
    Object box = new Box<String>() {};
//                                 ^ J09015 anonymous-constructor-inherits-varargs
//               ^^^ J09016 anonymous-creation-ignores-superclass-safevarargs
    Object nested = new Plain<List<String>>() {};
//                                            ^ J09015 anonymous-constructor-inherits-varargs
//                  ^^^ J09016 anonymous-creation-ignores-superclass-safevarargs
    Object plain = new Plain<String>() {};
}

enum Feature {
    ONE(new ArrayList<String>()) {
//     ^ J09016 anonymous-creation-ignores-superclass-safevarargs
    },
//~^^^ J09015 enum-constant-body-inherits-varargs
    TWO;

    @SafeVarargs
    Feature(List<String>... lists) { }
}
