//! verdict: javac 27.0.1.1 reject h=6a480897c7e4212e compiler.err.rule.completes.normally@2:77
class T { String g(int y) { return switch (y) { case 1 -> { String s = "a"; } default -> "b"; }; } }
                                                       // ^^^^^^^^^^^^^^^^^^^ J20006 rule-block-without-yield
