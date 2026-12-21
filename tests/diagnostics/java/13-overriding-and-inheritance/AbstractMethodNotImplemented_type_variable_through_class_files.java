//! tests: J13008 type-variable-through-class-files
//! verdict: javac 25.0.5 reject h=420e638164c8a28a compiler.err.does.not.override.abstract@5:1
import java.util.function.UnaryOperator;

class Upper implements UnaryOperator<String> {}
//~^ J13008 type-variable-through-class-files
