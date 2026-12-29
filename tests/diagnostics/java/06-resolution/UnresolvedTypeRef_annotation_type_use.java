//! verdict: javac 27.0.1.1 reject h=76b9f08179d0843d compiler.err.cant.resolve(-,kindname.class)@6:13 compiler.err.cant.resolve(-,kindname.class)@6:27 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:11 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@11:10 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:7 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:35 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@17:25 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@19:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@21:38 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@24:16
import java.util.List;

class Base {}

class Uses<@P T> extends @Q Base {
//          ^ J06007 unresolved-type-parameter-annotation
//                        ^ J06007 unresolved-type-use-annotation
    List<@A String> field;
//        ^ J06007 unresolved-type-use-annotation
    int @B [] array;
//       ^ J06007 unresolved-type-use-annotation
    <@C U> void generic() throws @D Exception {}
//    ^ J06007 unresolved-type-parameter-annotation
//                                ^ J06007 unresolved-type-use-annotation
    void body(Object o) {
        Object cast = (@F String) o;
//                      ^ J06007 unresolved-type-use-annotation
        Object created = new @G Object();
//                            ^ J06007 unresolved-type-use-annotation
        boolean test = o instanceof @H String;
//                                   ^ J06007 unresolved-type-use-annotation
    }
    java.util.@I List<String> qualified;
//             ^ J06007 unresolved-type-use-annotation
}
