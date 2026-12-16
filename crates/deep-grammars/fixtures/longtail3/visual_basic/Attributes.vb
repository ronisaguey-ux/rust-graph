Imports System

<Assembly: AssemblyVersion("1.0.0.0")>

Namespace Demo

    <Serializable()>
    Public Class Widget

        <Obsolete("use the new one")>
        Public Sub Old()

        End Sub

        Public Sub Take(<Out()> ByRef value As Integer, <MarshalAs(UnmanagedType.LPStr)> ByVal text As String)
        End Sub

    End Class

End Namespace
