//! tests: J08001 class-literals-lub-to-a-bounded-wildcard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=33eaf21b0332c906
import static java.util.Arrays.asList;

import java.util.List;

abstract class Tester {}

class PutTester extends Tester {}

class RemoveTester extends Tester {}

class ReplaceTester extends Tester {}

class Suite {
    static final List<? extends Class<? extends Tester>> TESTERS =
            asList(PutTester.class, RemoveTester.class, ReplaceTester.class);
}
