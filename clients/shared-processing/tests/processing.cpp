#include "YoloDetector.h"
#include <onnxruntime_cxx_api.h>
#include <algorithm>
#include <cmath>
#include <iostream>
#include <limits>
#include <optional>
#include <stdexcept>
#include <string>
#include <vector>

using namespace muselens::processing;
namespace {
void check(bool value) { if (!value) throw std::runtime_error("processing_check_failed"); }
template<class Function> void refuses(Function function) {
    try { function(); } catch (const DetectorError&) { return; }
    throw std::runtime_error("missing_processing_refusal");
}
void semantics() {
    const std::uint8_t pixels[]{255,0,0,255,0,0,255,255};
    const auto prepared = prepare_image({pixels,sizeof(pixels),2,1});
    check(prepared.left == 0 && prepared.top == 160 && prepared.tensor.size() == 3*640*640);
    check(prepared.tensor[0] == 114.0F/255.0F);
    check(prepared.tensor[160*640] == 1 && prepared.tensor[2*640*640+160*640] == 0);
    refuses([&] { (void)prepare_image({pixels,sizeof(pixels)-1,2,1}); });
    refuses([&] { (void)prepare_image({pixels,sizeof(pixels),0,1}); });
    PreparedImage image{{},640,640,1,0,0};
    std::vector<float> tensor(84*8400,0);
    const auto box = [&](std::size_t index,float score) {
        tensor[index]=320; tensor[8400+index]=320;
        tensor[2*8400+index]=100; tensor[3*8400+index]=200;
        tensor[4*8400+index]=score;
    };
    box(0,0.4F);
    tensor[(4+16)*8400]=0.9F; // A stronger dog class must not suppress independent person evidence.
    auto result=decode_people(tensor.data(),tensor.size(),image,0.4F);
    check(result.size()==1 && result[0].score==0.4F && result[0].x>=0 && result[0].width<=1);
    check(decode_people(tensor.data(),tensor.size(),image,0.41F).empty());
    box(1,0.8F);
    check(decode_people(tensor.data(),tensor.size(),image,0.4F).size()==1);
    tensor[4*8400]=0; tensor[4*8400+1]=0;
    check(decode_people(tensor.data(),tensor.size(),image,0.4F).empty());
    tensor[5]=std::numeric_limits<float>::quiet_NaN();
    refuses([&] { (void)decode_people(tensor.data(),tensor.size(),image,0.4F); });
    tensor[5]=0;
    refuses([&] { (void)decode_people(tensor.data(),tensor.size()-1,image,0.4F); });
    refuses([&] { (void)decode_people(tensor.data(),tensor.size(),image,-0.1F); });
}
void faint_people() {
    // The score of a photo that is not saved is told too, and changes nothing about the others.
    PreparedImage image{{},640,640,1,0,0};
    std::vector<float> tensor(84*8400,0);
    const auto box = [&](std::size_t index,float center,float score) {
        tensor[index]=center; tensor[8400+index]=320;
        tensor[2*8400+index]=100; tensor[3*8400+index]=200;
        tensor[4*8400+index]=score;
    };
    const auto seen = [&](float threshold) { return see_people(tensor.data(),tensor.size(),image,threshold); };
    check(seen(0.4F).people.empty() && seen(0.4F).best==0);
    box(0,100,0.2F);
    check(seen(0.4F).people.empty() && seen(0.4F).best==0.2F);
    check(seen(0.2F).people.size()==1 && seen(0.2F).best==0.2F);
    box(1,400,0.9F); box(2,405,0.5F);
    check(seen(0.4F).people.size()==1 && seen(0.4F).people[0].score==0.9F && seen(0.4F).best==0.9F);
    // Fainter ones than the program looks for are nothing, unless it is asked for them.
    box(0,100,0.005F); box(1,400,0); box(2,405,0);
    check(seen(0.4F).best==0 && seen(0.001F).people.size()==1);
    // A faint box without sense fails no photo that was judged before. A clear one still does.
    box(0,100,0.05F); tensor[2*8400]=-1;
    check(seen(0.4F).people.empty() && seen(0.4F).best==0);
    refuses([&] { (void)seen(0.05F); });
}
void decisions() {
    const auto decided=[](std::vector<float> scores,const Thresholds& thresholds) {
        std::vector<Detection> people;
        for(const auto score:scores) people.push_back({score,0,0,1,1});
        return std::string(muselens::processing::name(judge(people,thresholds)));
    };
    // One value: every person at or above it is certain, as before.
    const Thresholds one{0.4F,std::nullopt};
    check(one.lowest()==0.4F);
    check(decided({},one)=="no_human" && decided({0.39F},one)=="no_human");
    check(decided({0.4F},one)=="human" && decided({0.9F},one)=="human");
    // Two values: the band between them is uncertain, and a value belongs to the band above it.
    const Thresholds two{0.4F,0.2F};
    check(two.lowest()==0.2F);
    check(decided({},two)=="no_human" && decided({0.19F},two)=="no_human");
    check(decided({0.2F},two)=="uncertain" && decided({0.3F},two)=="uncertain" && decided({0.39F},two)=="uncertain");
    check(decided({0.4F},two)=="human" && decided({0.9F},two)=="human");
    check(decided({0.3F,0.9F},two)=="human");
}
}
int main(int argc,char** argv) {
    try {
        if(argc==3 && std::string(argv[1])=="--model-info") {
            const auto logger=[](void*,OrtLoggingLevel,const char*,const char*,const char*,const char*){};
            Ort::Env env(ORT_LOGGING_LEVEL_WARNING,"muselens-model-check",logger,nullptr);
            Ort::SessionOptions options;
            const auto path=std::filesystem::u8path(argv[2]);
            Ort::Session session(env,path.c_str(),options);
            std::cout<<"model-info runtime="<<YoloDetector::runtime_version()<<" inputs="<<session.GetInputCount()<<" outputs="<<session.GetOutputCount();
            for(const bool input:{true,false}) {
                auto type=input?session.GetInputTypeInfo(0):session.GetOutputTypeInfo(0);
                auto info=type.GetTensorTypeAndShapeInfo();
                std::cout<<(input?" input_shape=":" output_shape=");
                for(const auto dimension:info.GetShape()) std::cout<<dimension<<",";
                std::cout<<" type="<<info.GetElementType();
            }
            std::cout<<"\n";return 0;
        }
        semantics();
        faint_people();
        decisions();
        if(argc==2) {
            const std::vector<std::uint8_t> blank(320*256*4,255);
            YoloDetector cpu(std::filesystem::u8path(argv[1]),Device::Cpu);
            const auto on_cpu=cpu.infer({blank.data(),blank.size(),320,256},0.4F,Device::Cpu);
            check(on_cpu.provider=="onnx_cpu" && !on_cpu.human());
            YoloDetector automatic(std::filesystem::u8path(argv[1]));
            const auto selected=automatic.infer({blank.data(),blank.size(),320,256},0.4F);
            check(!selected.human() && (selected.provider=="onnx_cpu" || selected.provider=="onnx_coreml" || selected.provider=="onnx_cuda"));
            std::cout<<"processing checks passed semantics=true actual_model=true cpu=true auto="<<selected.provider
                     <<" fallback="<<selected.fallback<<"\n";
        } else {
            check(argc==1);
            std::cout<<"processing checks passed semantics=true actual_model=false\n";
        }
        return 0;
    } catch (const DetectorError& error) { std::cerr<<"processing checks failed kind="<<int(error.failure())<<"\n"; return 1; }
      catch (const Ort::Exception& error) {std::cerr<<"model check failed ort_code="<<int(error.GetOrtErrorCode())<<"\n";return 1;}
      catch (...) { std::cerr<<"processing checks failed\n"; return 1; }
}
