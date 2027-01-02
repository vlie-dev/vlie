//! tests: J15027 container-needs-type
//! verdict: javac 27.0.1.1 reject h=e49b29acd4868d2d compiler.err.invalid.repeatable.annotation.not.applicable@10:5 compiler.err.invalid.repeatable.annotation.not.applicable@14:9 compiler.err.invalid.repeatable.annotation.not.applicable@19:15 compiler.err.invalid.repeatable.annotation.not.applicable@27:19
import java.lang.annotation.*;

@Target({ElementType.TYPE_USE, ElementType.METHOD, ElementType.LOCAL_VARIABLE, ElementType.PARAMETER})
@Repeatable(Many.class) @interface A {}
@Target(ElementType.TYPE_USE) @interface Many { A[] value(); }

class C {
    @A @A void f() {}
    //~^ J15027 container-needs-type
    @A @A int g() { return 1; }
    void m() {
        @A @A var i = 0;
        //~^ J15027 container-needs-type
        @A @A int j = 0;
    }
    interface Task { int apply(int x); }
    Task f = (@A @A var i) -> i;
    //~^ J15027 container-needs-type
    Task g = (@A @A int i) -> i;
}

@Target({ElementType.TYPE_PARAMETER,ElementType.RECORD_COMPONENT,ElementType.TYPE})
@Repeatable(Types.class) @interface Tag {}
@Target(ElementType.TYPE) @interface Types { Tag[] value(); }
@Tag @Tag class D<@Tag @Tag T> {}
//~^ J15027 container-needs-type
record R(@Tag @Tag int n) {}
