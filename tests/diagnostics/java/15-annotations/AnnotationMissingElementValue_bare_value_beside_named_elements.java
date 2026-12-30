//! verdict: javac 27.0.1.1 reject h=c8378aef12a55805 compiler.err.annotation.value.must.be.name.value@13:12 compiler.err.annotation.value.must.be.name.value@15:22 compiler.err.annotation.value.must.be.name.value@17:22 compiler.err.annotation.value.must.be.name.value@19:22 compiler.err.annotation.value.must.be.name.value@22:22 compiler.err.annotation.value.must.be.name.value@24:22 compiler.err.annotation.value.must.be.name.value@26:12 compiler.err.duplicate.annotation.member.value@26:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@29:19 compiler.err.annotation.value.must.be.name.value@29:24 compiler.err.annotation.value.must.be.name.value@34:9
// A bare value beside another element names none, whatever form it has and
// wherever it stands, and the elements with a name are checked as ever.
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@interface Named {
    String value() default "";
    int size() default 0;
}

class Mixed {
    @Named("a", size = 1) int first;
//         ^ J01101
    @Named(size = 1, "a") int string;
//                   ^ J01101
    @Named(size = 1, 5) int number;
//                   ^ J01101
    @Named(size = 1, {"a"}) int array;
//                   ^ J01101
//                   ^ J15034
    @Named(size = 1, @Deprecated) int annotation;
//                   ^ J01101
    @Named(size = 1, size) int name;
//                   ^ J01101
    @Named("a", size = 1, size = 2) int repeated;
//         ^ J01101
//                        ^ J15012
    @Named(size = "a", "a") int mistyped;
//                ^ J15004
//                     ^ J01101
}

@Target("a", value = { ElementType.TYPE, ElementType.TYPE })
//      ^ J01101
//                                       ^ J15013
@interface Repeated {}
