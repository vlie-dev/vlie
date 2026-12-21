//! verdict: javac 25.0.5 reject h=a47fe382752e8c37 compiler.err.label.already.in.use@2:46
class Foo { void bar() { loop: while(true) { loop: for(int i=0;i<10;i++) {} } } }
//                                           ^ J05004 nested-same-label
