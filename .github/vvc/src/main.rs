use gstreamer as gst;
use gst::prelude::*;

fn main() {
    gst::init().unwrap();
    gstvvdec::plugin_register_static().unwrap();
    for name in ["vvc1", "vvi1"] {
        let pipeline = gst::parse::launch(&format!(
            "filesrc location=tests/media/fixtures/{name}.mp4 ! qtdemux ! h266parse ! vvdec ! fakesink name=output sync=false"
        )).unwrap().downcast::<gst::Pipeline>().unwrap();
        let bus = pipeline.bus().unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let msg = bus.timed_pop_filtered(gst::ClockTime::from_seconds(30), &[gst::MessageType::Eos, gst::MessageType::Error]).unwrap();
        if let gst::MessageView::Error(err) = msg.view() {panic!("{err:?}");}
        let n = pipeline.by_name("output").unwrap().property::<gst::Structure>("stats").get::<u64>("rendered").unwrap();
        pipeline.set_state(gst::State::Null).unwrap();
        println!("{name} decoded {n} frames");
        assert_eq!(n, 12);
    }
}
