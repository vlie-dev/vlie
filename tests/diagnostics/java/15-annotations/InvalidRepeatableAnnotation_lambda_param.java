//! tests: J15006 repeat-on-lambda-parameter
//! verdict: javac 27.0.1.1 reject h=640ef5ec2a258988 compiler.err.duplicate.annotation.missing.container@8:46 compiler.err.duplicate.annotation.missing.container@11:49
import java.util.function.Function;

class Holder {
    @interface Tag {}

    Function<Integer, Integer> typed = (@Tag @Tag Integer a) -> a;
    //                                       ^^^^ J15006 repeat-on-lambda-parameter

    Function<Integer, Integer> inferred = (@Tag @Tag var b) -> b;
    //                                          ^^^^ J15006 repeat-on-lambda-parameter
}
