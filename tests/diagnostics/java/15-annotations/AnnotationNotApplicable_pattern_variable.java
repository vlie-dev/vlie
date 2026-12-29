//! tests: J15002 pattern-variable-not-targeted
//! verdict: javac 27.0.1.1 reject h=1faa59b2f8a6cd92 compiler.err.annotation.type.not.applicable@19:29 compiler.err.annotation.type.not.applicable@21:39 compiler.err.annotation.type.not.applicable@23:37 compiler.err.annotation.type.not.applicable@25:37 compiler.err.annotation.type.not.applicable@27:41 compiler.err.annotation.type.not.applicable@29:37 compiler.err.annotation.type.not.applicable@35:18 compiler.err.annotation.type.not.applicable@37:22
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.FIELD)
@interface OnField {}

@Target(ElementType.PARAMETER)
@interface OnParameter {}

@Target({ElementType.METHOD, ElementType.TYPE})
@interface OnMember {}

record Box(Object value) {}

class Patterns {
    boolean tested(Object o) {
        return o instanceof @OnParameter String s
//~^ J15002 pattern-variable-not-targeted
                || o instanceof final @OnField Integer i
//~^ J15002 pattern-variable-not-targeted
                || o instanceof Box(@OnField Long n)
//~^ J15002 pattern-variable-not-targeted
                || o instanceof Box(@OnParameter var v)
//~^ J15002 pattern-variable-not-targeted
                || o instanceof Box(Box(@OnMember Short sh))
//~^ J15002 pattern-variable-not-targeted
                || o instanceof Box(@OnField String _);
//~^ J15002 pattern-variable-not-targeted
    }

    void matched(Object o) {
        switch (o) {
            case @OnParameter Integer i -> {}
//~^ J15002 pattern-variable-not-targeted
            case Box(@OnMember final var v) -> {}
//~^ J15002 pattern-variable-not-targeted
            default -> {}
        }
    }
}
