Imports System
Imports System.Collections.Generic

Option Strict On

#Region "Colons"

Namespace Demo

    Public Class Colons
        Private _value As Integer
        Private Shared ReadOnly s_table As Colons()()

        Public Sub Run(ByVal flag As Boolean)
            If flag Then _value = 1 Else _value = 2
            If flag Then Return
            If flag Then
                _value = 3 : _value = 4
            ElseIf _value > 0 Then _value = 5
            Else : _value = 0
            End If
            For index As Integer = 0 To 2 : _value = _value + index : Next
            While _value > 0 : _value = _value - 1 : End While
            Select Case _value
                Case 1 : Return
                Case 2 To 4
                    _value = 0
                Case Is > 4 : _value = 1
                Case Else
                    _value = -1
            End Select
        End Sub

        Public Sub Spread(
                ByVal a As Integer,
                ByVal b As Integer)
        End Sub

        Public Sub Spread2(ByVal a As Integer, _
                           ByVal b As Integer)
        End Sub

        Public Function Pick(ByVal a As String, ByVal b As String) As String
            Return If(a, b)
        End Function

        Public Function Kind() As AttributeTargets
            Return AttributeTargets.Class
        End Function

        Public Function Maybe() As Integer?
            Dim x As Integer? = Nothing
            Return x
        End Function

        Public Sub CallBase()
            MyBase.New()
        End Sub

        Public Property P As Integer
            Get : Return 0 : End Get
            Set(ByVal value As Integer) : _value = value : End Set
        End Property

        Public Shared Operator =(ByVal a As Colons, ByVal b As Colons) As Boolean
            Return True
        End Operator

        Public Event Changed As EventHandler

        Public Delegate Sub Handler(ByVal sender As Object)

        Public Iterator Function EachOne() As IEnumerable(Of Integer)
            Return Nothing
        End Function

        Public Sub Many(ByVal ParamArray args() As Object)
        End Sub

    End Class

End Namespace

#End Region
