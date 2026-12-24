using System.Net;
using Gua.Core;
using Gua.Runtime;
using Gua.Stride;
using Stride.Core.Mathematics;
using Stride.Engine;
using Stride.Games;
using Stride.Graphics;
using Stride.Rendering;
using Stride.Rendering.Compositing;
using Stride.Rendering.UI;
using Stride.UI;
using Stride.UI.Controls;
using Stride.UI.Panels;

internal sealed class CounterGame : Game
{
    private StrideUiAdapter? adapter;
    private readonly bool simulation = Environment.GetEnvironmentVariable("GUA_GAME_TIME_FIXTURE") == "1";
    private readonly HashSet<ulong> moving = new();
    private TextBlock? position;

    [STAThread]
    private static void Main(string[] args)
    {
        using var game = new CounterGame { AutoLoadDefaultSettings = false };
        game.GraphicsDeviceManager.PreferredBackBufferWidth = args.Length > 0 ? int.Parse(args[0]) : 960;
        game.GraphicsDeviceManager.PreferredBackBufferHeight = args.Length > 1 ? int.Parse(args[1]) : 540;
        game.Run();
    }

    protected override Task LoadContent()
    {
        Window.Title = "Gua | Stride UI";
        var camera = new CameraComponent();
        var compositor = GraphicsCompositorHelper.CreateDefault(false, camera: camera, clearColor: new Color(14, 21, 37));
        compositor.RenderFeatures.Add(new UIRenderFeature
        {
            RenderStageSelectors =
            {
                new SimpleGroupToRenderStageSelector
                {
                    RenderStage = compositor.RenderStages.Single(stage => stage.Name == "Transparent"),
                },
            },
        });
        SceneSystem.GraphicsCompositor = compositor;
        var scene = SceneSystem.SceneInstance.RootScene;
        scene.Entities.Add(new Entity { camera });
        scene.Entities.Add(new Entity("Menu")
        {
            new UIComponent
            {
                Page = BuildPage(Content.Load<SpriteFont>("Interface")),
                Resolution = new Vector3(800, 450, 1000),
                ResolutionStretch = ResolutionStretch.FixedWidthAdaptableHeight,
            },
        });

        adapter = new StrideUiAdapter();
        if (simulation)
        {
            var actor = new Entity("Actor");
            scene.Entities.Add(actor);
            adapter.Runtime.PublishGameInputActions("gameplay", [
                new("right", "Move right", GuaGameInputValueType.Button, Holdable: true),
            ]);
            adapter.Runtime.EnableGameInput(GuaGameInputCapabilities.Semantic, moving.Clear);
            adapter.Runtime.BindGameTime(new(20000, GuaGameTimeScope.GameLogic, GuaGameTimeControls.All), tick =>
            {
                if (moving.Count != 0) actor.Transform.Position += Vector3.UnitX * (float)(50 * tick.DeltaSeconds);
                position!.Text = "Position " + (int)actor.Transform.Position.X;
            }, paused: true, scale: .8);
        }
        var port = int.Parse(Environment.GetEnvironmentVariable("GUA_BRIDGE_PORT") ?? "8765");
        var key = Environment.GetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY");
        Environment.SetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY", null);
        var started = key == null
            ? adapter.Runtime.StartInspectorBridge(port)
            : adapter.Runtime.StartNetworkInspectorBridge(IPAddress.Loopback, key, port);
        if (!started)
            throw new InvalidOperationException($"Could not start the Gua loopback bridge on port {port}.");
        Console.WriteLine(adapter.Runtime.InspectorBridgeUrl);
        return Task.CompletedTask;
    }

    private UIPage BuildPage(SpriteFont font)
    {
        TextBlock Label(string text, float size) => new()
        {
            Font = font, Text = text, TextSize = size, TextColor = Color.White,
            VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center,
        };
        var panel = new Canvas { Name = "Menu", Width = 400, Height = 300, BackgroundColor = new Color(31, 43, 67) };
        var count = 0;
        var counter = Label("Count 0", 32);
        if (simulation)
        {
            position = Label("Position 0", 32);
            return new UIPage { RootElement = new Grid { Name = "Simulation", Children = { position } } };
        }
        var increment = new Button
        {
            Content = Label("Increment", 22), Width = 320, Height = 56, BackgroundColor = new Color(0, 127, 121),
        };
        increment.Click += (_, _) => counter.Text = $"Count {++count}";
        var player = new EditText
        {
            Name = "Player", Font = font, Text = "Guest", TextSize = 22, TextColor = Color.White,
            Width = 320, Height = 48, MaxLength = 18, BackgroundColor = new Color(55, 76, 113),
        };
        void Place(UIElement control, float x, float y)
        {
            control.SetCanvasAbsolutePosition(new Vector3(x, y, 0));
            panel.Children.Add(control);
        }
        counter.SetCanvasPinOrigin(new Vector3(0.5f, 0, 0));
        Place(counter, 200, 22);
        Place(increment, 40, 88);
        Place(Label("Player", 17), 40, 176);
        Place(player, 40, 208);
        return new UIPage
        {
            RootElement = new Grid { Name = "Counter", BackgroundColor = new Color(14, 21, 37), Children = { panel } },
        };
    }

    protected override void Update(GameTime gameTime)
    {
        base.Update(gameTime);
        if (simulation) adapter?.UpdateSimulation(ApplyInput);
    }

    private bool ApplyInput(GuaGameInputRequest request)
    {
        if (request.Operation is GuaGameInputOperation.Release or GuaGameInputOperation.ReleaseAll)
            moving.Remove(request.OwnerId);
        else if (request.Operation == GuaGameInputOperation.Set && request.Target == "right")
        {
            if (request.ValueJson == "true") moving.Add(request.OwnerId);
            else moving.Remove(request.OwnerId);
        }
        else return false;
        return true;
    }

    protected override void Draw(GameTime gameTime)
    {
        base.Draw(gameTime);
        adapter?.AfterDraw(this, "counter");
    }

    protected override void Destroy()
    {
        adapter?.Dispose();
        base.Destroy();
    }
}
