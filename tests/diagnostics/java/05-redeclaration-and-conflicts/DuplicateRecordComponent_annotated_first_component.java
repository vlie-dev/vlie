//! verdict: javac 25.0.5 reject h=549a8e427b8542b5 compiler.err.already.defined(-,kindname.method)@3:13 compiler.err.already.defined(-,kindname.record.component)@3:24
@interface A {}
record R(@A int i, int i) {}
//                     ^ J05014 annotated-first-component
//          ^ J05014 annotated-first-component
