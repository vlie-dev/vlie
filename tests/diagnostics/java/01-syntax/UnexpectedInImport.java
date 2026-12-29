//! verdict: javac 27.0.1.1 reject h=63be0f0fb316aab1 compiler.err.expected@2:11 compiler.err.class.method.or.field.expected@2:16
import foo @bar;
//        ^ J01001 annotation-after-import-name
//             ^ J01027 annotations-before-semicolon
