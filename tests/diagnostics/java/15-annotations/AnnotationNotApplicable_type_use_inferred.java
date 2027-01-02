//! tests: J15002 type-use-needs-type
//! verdict: javac 27.0.1.1 reject h=3671c4f95d02ccaf compiler.err.annotation.type.not.applicable@11:5 compiler.err.annotation.type.not.applicable@13:9 compiler.err.annotation.type.not.applicable@20:9 compiler.err.annotation.type.not.applicable@24:14 compiler.err.annotation.type.not.applicable@27:28 compiler.err.annotation.type.not.applicable@31:19
import java.lang.annotation.*;

@Target(ElementType.TYPE_USE) @interface TypeOnly {}
@Target({ElementType.TYPE_USE, ElementType.METHOD, ElementType.LOCAL_VARIABLE, ElementType.PARAMETER}) @interface Both {}

@TypeOnly class C<@TypeOnly T> {
    @TypeOnly C() {}
    @TypeOnly int field;
    @TypeOnly void bad() {}
    //~^ J15002 type-use-needs-type
    <U> @TypeOnly void generic() {}
    //~^ J15002 type-use-needs-type
    @Both void allowed() {}
    @TypeOnly int value() { return 0; }
    interface Task { int apply(int x); }
    record R(String s) {}
    void body(Object o, int[] values) {
        @TypeOnly var a = 1;
        //~^ J15002 type-use-needs-type
        @Both var b = 1;
        @TypeOnly int c = 1;
        for (@TypeOnly var d : values) {}
        //~^ J15002 type-use-needs-type
        for (@TypeOnly int e : values) {}
        if (o instanceof R(@TypeOnly var s)) {}
        //~^ J15002 type-use-needs-type
        if (o instanceof R(@Both var s)) {}
        if (o instanceof R(@TypeOnly String s)) {}
        Task f = (@TypeOnly var v) -> v;
        //~^ J15002 type-use-needs-type
        Task g = (@Both var v) -> v;
        Task h = (@TypeOnly int v) -> v;
    }
}
