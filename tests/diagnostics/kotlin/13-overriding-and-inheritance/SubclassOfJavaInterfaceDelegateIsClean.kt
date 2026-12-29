//! expect: none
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
