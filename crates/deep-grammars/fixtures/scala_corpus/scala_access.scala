package demo

private[demo] class Scoped {
  private[this] val hidden = 1
  protected[Scoped] def shown: Int = hidden
  private[demo] def nested: Int = hidden
}

private[demo] object ScopedObject {
  private[this] val secret = "x"
}
