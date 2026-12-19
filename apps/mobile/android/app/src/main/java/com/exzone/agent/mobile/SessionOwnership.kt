package com.exzone.agent.mobile

/** Origin metadata determines when a cookie jar must be cleared; it never grants server authority. */
class SessionOwnership(private val read: () -> String?, private val persist: (String?) -> Boolean) {
    fun canReuse(address: ConnectionAddress): Boolean = read() == address.origin
    fun invalidateBeforeClearing(): Boolean = persist(null)
    fun claimEmptyJar(address: ConnectionAddress): Boolean = persist(address.origin)
}
