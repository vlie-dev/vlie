//! verdict: javac 25.0.5 reject h=921214839220c84b compiler.err.expected@2:22
import java.util.List
//                   ^ J01001 import-before-declaration
class A { List<String> l; }
