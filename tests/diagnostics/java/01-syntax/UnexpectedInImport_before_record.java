//! verdict: javac 27.0.1.1 reject h=60e3e81c101c8a0c compiler.err.expected@2:22
import java.util.List foo
//                    ^ J01036 stray-token-before-declaration
record A(List<String> l) {}
