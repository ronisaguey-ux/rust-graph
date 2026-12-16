Imports System
Imports System.Collections.Generic

Option Strict On

Namespace Demo

    <Serializable()>
    Public NotInheritable Class Bag(Of TItem)
        Inherits List(Of TItem)
        Implements IDisposable

        Private ReadOnly _values() As Integer = {1, 2, 3}
        Private _count As Integer = &H10

        Friend Enum Flags As Integer
            None = 0,
            First = 1,
            All = First,
        End Enum

        Public Overloads Function CountItems() As Integer
            Return _values.Length
        End Function

        Public Property Item(ByVal index As Integer) As TItem
            Get
                Return Me(index)
            End Get
            Set(ByVal value As TItem)
                Me(index) = value
            End Set
        End Property

        Public Sub Dispose() Implements IDisposable.Dispose
        End Sub

        Public Sub Jump()
            GoTo done
again:
            _count = _count - 1
done:
        End Sub

        Public Sub Locked()
            SyncLock Me
                _count = 0
            End SyncLock
        End Sub

        Public Sub Resize(ByVal n As Integer)
            ReDim Preserve _values(n)
        End Sub

        Public Function Classify(ByVal n As Integer) As String
            Select Case n
                Case 1 To 5
                    Return "small"
                Case Is > 5
                    Return "big"
                Case Else
                    Return "other"
            End Select
        End Function

        Public Sub UseIt()
            Using stream As New System.IO.MemoryStream()
                stream.Flush()
            End Using
        End Sub

    End Class

End Namespace
