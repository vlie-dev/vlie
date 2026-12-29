//! verdict: javac 27.0.1.1 reject h=0cdc55038cc58f8d compiler.err.illegal.record.component.name@2:19
record Box(Object clone, int n) {}
        // ^^^^^^^^^^^^ J14011 protected-object-method-name
