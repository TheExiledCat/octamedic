use ggez::{
    Context, GameResult,
    event::{EventHandler, MouseButton},
    graphics::{Canvas, Color, DrawParam, Image, ImageFormat, Sampler},
    input::{keyboard::KeyInput, mouse},
    winit::window::Window,
};
use octamedic_core::amiga::clock::VideoStandard;
use rustuition::{profiler::FramePhase, rect::Point, screen::Viewport, target::BatchedCanvas};

use crate::{
    app::{
        app::{App, CURSOR, CURSOR_SCALE, WindowHost},
        fullscreen, screen,
    },
    framework::{event::from_winit_button, keys},
};

pub struct GgezRunner {
    app: App,
    // native res, scaled up into the window
    screen: Image,
    // what `screen` is sized for
    screen_video: VideoStandard,
    cursor: Image,
}

impl GgezRunner {
    pub fn new(ctx: &mut Context, app: App) -> GameResult<Self> {
        mouse::set_cursor_hidden(ctx, true);
        let video = app.video();
        return Ok(Self {
            screen: screen_image(ctx, video),
            screen_video: video,
            cursor: Image::from_bytes(ctx, CURSOR)?,
            app,
        });
    }

    // ggez keeps ModifiersChanged to itself, so the app gets its keyboard state instead
    fn sync_mods(&mut self, ctx: &Context) {
        self.app
            .modifiers_changed(keys::from_ggez_mods(ctx.keyboard.active_mods()));
    }

    fn mouse_button(&mut self, ctx: &Context, button: MouseButton, pressed: bool, x: f32, y: f32) {
        if let Some(button) = from_winit_button(button) {
            self.sync_mods(ctx);
            self.app.mouse_button(button, pressed, x, y);
        }
    }

    fn render_screen(&mut self, ctx: &mut Context) -> GameResult<Image> {
        if self.app.filters_on() {
            self.app.paint_frame();
            let frame = self.app.frame();
            return Ok(Image::from_pixels(
                ctx,
                &frame.to_rgba(),
                ImageFormat::Rgba8UnormSrgb,
                frame.width() as u32,
                frame.height() as u32,
            ));
        }
        let area = screen(self.app.video()).rect();
        let mut canvas = Canvas::from_image(ctx, self.screen.clone(), Color::BLACK);
        canvas.set_sampler(Sampler::nearest_clamp());
        {
            let mut target = BatchedCanvas::new(&ctx.gfx, &mut canvas, area);
            self.app.paint(&mut target);
        }
        // after the batched fills are flushed, so it's on top
        let Point { x, y } = self.app.pointer();
        let cursor = DrawParam::new()
            .dest([x as f32, y as f32])
            .scale(CURSOR_SCALE);
        canvas.draw(&self.cursor, cursor);
        self.app.lap(FramePhase::Paint);
        canvas.finish(ctx)?;
        return Ok(self.screen.clone());
    }
}

impl EventHandler for GgezRunner {
    fn update(&mut self, ctx: &mut Context) -> GameResult {
        self.app.update(ctx);
        if self.app.video() != self.screen_video {
            self.screen_video = self.app.video();
            self.screen = screen_image(ctx, self.screen_video);
        }
        return Ok(());
    }

    fn draw(&mut self, ctx: &mut Context) -> GameResult {
        let picture = self.render_screen(ctx)?;
        let mut frame = Canvas::from_frame(ctx, Color::BLACK);
        frame.set_sampler(Sampler::nearest_clamp());
        let Viewport { x, y, w, h } = self.app.viewport();
        frame.draw(
            &picture,
            DrawParam::new()
                .dest([x, y])
                .scale([w / picture.width() as f32, h / picture.height() as f32]),
        );
        frame.finish(ctx)?;
        self.app.lap(FramePhase::Present);
        self.app.wait_for_next_frame();
        return Ok(());
    }

    fn resize_event(&mut self, ctx: &mut Context, _width: f32, _height: f32) -> GameResult {
        self.app.resized(drawable_size(ctx));
        return Ok(());
    }

    fn mouse_motion_event(
        &mut self,
        ctx: &mut Context,
        x: f32,
        y: f32,
        _dx: f32,
        _dy: f32,
    ) -> GameResult {
        self.sync_mods(ctx);
        self.app.mouse_moved(x, y);
        return Ok(());
    }

    fn mouse_button_down_event(
        &mut self,
        ctx: &mut Context,
        button: MouseButton,
        x: f32,
        y: f32,
    ) -> GameResult {
        self.mouse_button(ctx, button, true, x, y);
        return Ok(());
    }

    fn mouse_button_up_event(
        &mut self,
        ctx: &mut Context,
        button: MouseButton,
        x: f32,
        y: f32,
    ) -> GameResult {
        self.mouse_button(ctx, button, false, x, y);
        return Ok(());
    }

    // ggez has already made a trackpad's pixels logical
    fn mouse_wheel_event(&mut self, ctx: &mut Context, x: f32, y: f32) -> GameResult {
        self.sync_mods(ctx);
        self.app.wheel([x, y]);
        return Ok(());
    }

    // true cancels the quit
    fn quit_event(&mut self, ctx: &mut Context) -> GameResult<bool> {
        let closing = self.app.close_requested();
        if closing {
            fullscreen::leave(ctx.gfx.window());
        }
        return Ok(!closing);
    }

    fn key_down_event(&mut self, ctx: &mut Context, input: KeyInput, repeated: bool) -> GameResult {
        self.sync_mods(ctx);
        self.app
            .key_down(input.keycode.map(keys::from_winit), repeated);
        return Ok(());
    }

    fn key_up_event(&mut self, ctx: &mut Context, input: KeyInput) -> GameResult {
        self.sync_mods(ctx);
        self.app.key_up(input.keycode.map(keys::from_winit));
        return Ok(());
    }

    fn text_input_event(&mut self, ctx: &mut Context, character: char) -> GameResult {
        self.sync_mods(ctx);
        self.app.text(character);
        return Ok(());
    }
}

impl WindowHost for Context {
    fn window(&self) -> &Window {
        return self.gfx.window();
    }

    fn drawable_size(&self) -> [f32; 2] {
        return drawable_size(self);
    }

    fn set_title(&mut self, title: &str) {
        self.gfx.set_window_title(title);
    }

    fn request_quit(&mut self) {
        Context::request_quit(self);
    }
}

pub fn drawable_size(ctx: &Context) -> [f32; 2] {
    let (width, height) = ctx.gfx.drawable_size();
    return [width, height];
}

fn screen_image(ctx: &Context, video: VideoStandard) -> Image {
    let screen = screen(video);
    return Image::new_canvas_image(
        ctx,
        ctx.gfx.surface_format(),
        screen.width as u32,
        screen.height as u32,
        1,
    );
}
