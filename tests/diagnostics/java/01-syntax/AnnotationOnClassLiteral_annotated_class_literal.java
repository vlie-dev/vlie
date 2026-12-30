//! verdict: javac 27.0.1.1 reject h=f21df028459c3eea compiler.err.no.annotations.on.dot.class@9:39
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
@interface Marked {}

class Literals {
    Object type = @Marked String.class;
//~^ J01088 annotated-class-literal
}
