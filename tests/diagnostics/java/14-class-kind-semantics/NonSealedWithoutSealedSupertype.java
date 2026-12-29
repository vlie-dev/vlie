//! verdict: javac 27.0.1.1 reject h=8d4f5a5e77db8bea compiler.err.non.sealed.with.no.sealed.supertype@4:12 compiler.err.non.sealed.with.no.sealed.supertype@9:12
class Base {}

non-sealed class Child extends Base {}
//~^ J14023 non-sealed-class-of-an-open-superclass

interface Shape {}

non-sealed interface Round extends Shape {}
//~^ J14023 non-sealed-interface-of-an-open-superinterface
