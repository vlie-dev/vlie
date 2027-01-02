//! tests: J15006 declaration-heads
//! verdict: javac 27.0.1.1 reject h=b38c9f9874dff1fc compiler.err.duplicate.annotation.missing.container@7:12 compiler.err.duplicate.annotation.missing.container@9:9 compiler.err.duplicate.annotation.missing.container@12:13
import java.lang.annotation.*;

@Target(ElementType.TYPE_PARAMETER) @interface A {}
@Target(ElementType.RECORD_COMPONENT) @interface B {}
class C<@A @A T, @A U> {
    //~^ J15006 declaration-heads
    <@A @A V> void f() {}
    //~^ J15006 declaration-heads
}
record R(@B @B int n, @B int m) {}
//~^ J15006 declaration-heads
