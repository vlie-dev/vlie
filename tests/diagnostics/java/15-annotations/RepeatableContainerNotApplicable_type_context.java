//! verdict: javac 27.0.1.1 reject h=64f44d92f51fd49f compiler.err.invalid.repeatable.annotation.not.applicable.in.context@12:10
import java.lang.annotation.ElementType;
import java.lang.annotation.Repeatable;
import java.lang.annotation.Target;
import java.util.List;
@Target({ElementType.TYPE_USE, ElementType.METHOD})
@Repeatable(Uses.class)
@interface Use { int value(); }
@Target(ElementType.METHOD)
@interface Uses { Use[] value(); }
class Holder {
    List<@Use(1) @Use(2) String> names;
    //~^ J15027 container-not-applicable-in-type-context
}
