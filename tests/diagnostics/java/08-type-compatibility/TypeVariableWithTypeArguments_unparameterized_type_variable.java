//! tests: J08031 unparameterized-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d0cf05ffe6a8c3bc
import java.util.List;

class TypeVariableWithTypeArgumentsValid<T> {
    List<T> items;
}
