//! tests: J15006 same-simple-name-other-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9ce691224a1f6bb4
// ===== file: jx/Generated.java =====
package jx;

public @interface Generated {
	String value();
}
// ===== file: lx/Generated.java =====
package lx;

public @interface Generated {
}
// ===== file: p/C.java =====
// JLS 9.7.5 forbids repeating one annotation *type*, not one simple name. These
// two `Generated` annotations are distinct types in distinct packages, so the
// declaration carries one of each and neither has to be @Repeatable — the shape
// lombok's generated code uses, where `@javax.annotation.Generated`,
// `@jakarta.annotation.Generated` and `@lombok.Generated` sit on one method.
package p;

class C {
	@jx.Generated("tool")
	@lx.Generated
	int f;
}
