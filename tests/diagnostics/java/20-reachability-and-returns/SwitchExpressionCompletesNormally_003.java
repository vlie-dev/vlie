//! verdict: javac 25.0.5 reject h=5ff263aced7e360f compiler.err.rule.completes.normally@3:92
//! varies: the arm's `yield` sits in a loop that can exit
class T { int h(int y, boolean b) { return switch (y) { case 1 -> { while (b) { yield 1; } } default -> 0; }; } }
                                                               // ^^^^^^^^^^^^^^^^^^^^^^^^^^ J20006 yield-on-some-paths
