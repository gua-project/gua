using Godot;

// The staging script includes the same scene as the GDScript sample. There
// is one adapter and one bridge. No game controls need a Gua subclass.
public partial class CompositeUi : Node
{
    public override void _Ready()
    {
        var fixture = GD.Load<PackedScene>("res://Saves.tscn").Instantiate<Control>();
        AddChild(fixture);
    }
}
