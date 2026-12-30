//! tests: J13004 class-type-variable-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cb6f1d9fca293efd
// The overridden method returns its declaring class's type *variable* `C`,
// which `Impl` binds to `Node` — a correct covariant override. `C` was resolved
// as a class name, so the unrelated class `C` that happens to be visible in the
// same package won the lookup and the override was reported incompatible.
// Descriptive type-variable names (`Key`, `Node`, `Type`, `Context`) collide
// with real classes often; lombok's `@SuperBuilder` output is the shape that
// surfaced it.
class C {
}

abstract class Builder<C, B> {
	public abstract C build();

	protected abstract B self();
}

final class Impl extends Builder<Node, Impl> {
	@Override
	public Node build() {
		return null;
	}

	@Override
	protected Impl self() {
		return this;
	}
}

class Node {
}
