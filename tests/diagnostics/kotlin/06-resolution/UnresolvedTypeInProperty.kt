//! verdict: kotlinc 2.4.20 reject h=4422a3ddef1cb837 UNRESOLVED_REFERENCE@2:14 UNRESOLVED_REFERENCE@2:31
val service: PaymentGateway = connect() //~ K06004
          // ^^^^^^^^^^^^^^ K06001
val retries: Int = 3
