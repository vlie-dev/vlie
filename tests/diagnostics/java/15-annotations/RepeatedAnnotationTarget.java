//! verdict: javac 27.0.1.1 reject h=46c8c2d9c10f1865 compiler.err.repeated.annotation.target@5:59
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.TYPE, ElementType.METHOD, ElementType.TYPE})
//                                             ^ J15013 target-listed-twice
@interface Marker {}
