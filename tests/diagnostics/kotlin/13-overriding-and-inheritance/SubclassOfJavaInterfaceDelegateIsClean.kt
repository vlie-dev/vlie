//! tests: K13005 delegated-member
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1d1029c574f48392
import java.sql.Connection
import java.sql.SQLTransientException

private open class ConnectionSpy(private val connection: Connection) : Connection by connection {
    var commitCalled = false

    override fun commit() {
        commitCalled = true
    }
}

private class ExceptionOnCommitConnection(connection: Connection) : ConnectionSpy(connection) {
    override fun commit() {
        super.commit()
        throw SQLTransientException()
    }
}
