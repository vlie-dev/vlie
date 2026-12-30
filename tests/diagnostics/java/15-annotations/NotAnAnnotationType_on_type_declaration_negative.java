//! tests: J15005 member-class-outside-its-scope
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5fb84d04c253fab9
// JLS 6.3: a member type's scope is the *body* of its class. An annotation that
// modifies a type declaration sits outside that body, so `Foo`'s own nested
// class does not shadow the same-named annotation from the enclosing scope.
// Elasticsearch's `@TestCaseOrdering` on a class that also declares a nested
// `class TestCaseOrdering` is the shape javac accepts and this must not flag.
@interface Ordering {
}

@Ordering
class Foo {
	static class Ordering {
	}
}
