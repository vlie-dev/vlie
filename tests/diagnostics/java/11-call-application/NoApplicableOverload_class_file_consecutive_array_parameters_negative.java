//! tests: J11002 class-file-consecutive-array-parameters
//! expect: none
//! verdict: javac 27.0.1.1 accept h=51f1c30b5959ff0b
// A class-file method whose generic signature holds an array parameter and
// then a varargs one, as jakarta.validation's
// `validateConstructorParameters(Constructor<? extends T>, Object[],
// Class<?>...)`, takes an `Object[]` and no groups: each `[` of the
// signature opens its own parameter's dimension.
// ===== file: classpath/lib/v/Validator.java =====
package v;

import java.lang.reflect.Constructor;
import java.util.Set;

public interface Validator {
    <T> Set<T> validateConstructorParameters(Constructor<? extends T> constructor, Object[] values, Class<?>... groups);

    <T> Set<T> validateParameters(T object, Object[] values, Class<?>... groups);
}
// ===== file: Use.java =====
import java.lang.reflect.Constructor;
import java.util.Set;
import v.Validator;

class Use {
    Set<String> check(Validator validator, Constructor<String> constructor, Object[] arguments) {
        validator.validateParameters("x", arguments);
        return validator.validateConstructorParameters(constructor, arguments);
    }
}
