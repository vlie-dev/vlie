//! verdict: javac 25.0.5 reject h=1b267d5b83d64e6e compiler.err.cant.resolve(-,kindname.class)@2:2 compiler.err.expected@2:10
@Bar(true abc) class C { }
       // ^^^ J01035 name-after-element-value
//~^^ J06007 unresolved-annotation-type
