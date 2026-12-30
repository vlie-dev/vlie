//! tests: J15002 pattern-variable-target
//! tests: J15002 unnamed-pattern-annotation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f5780843a2f211e3
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.LOCAL_VARIABLE)
@interface OnLocal {}

@Target(ElementType.PARAMETER)
@interface OnParameter {}

@Target({ElementType.FIELD, ElementType.LOCAL_VARIABLE})
@interface OnFieldOrLocal {}

record Box(Object value) {}

class Patterns {
    boolean tested(Object o) {
        return o instanceof @OnLocal String s
                || o instanceof final @OnFieldOrLocal Integer i
                || o instanceof Box(@OnLocal Long n)
                || o instanceof Box(@OnFieldOrLocal var v)
                || o instanceof Box(Box(@OnLocal Short sh))
                || o instanceof Box(@OnLocal String _)
                || o instanceof Box(@OnParameter _);
    }

    void matched(Object o) {
        switch (o) {
            case @OnLocal Integer i -> {}
            case Box(@OnLocal final var v) -> {}
            case @OnParameter _ -> {}
        }
    }
}
